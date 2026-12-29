use serde_json::{Map, Value, json};
use std::collections::HashMap;
use uuid::Uuid;

use crate::catalog::importers::lua::{self, Lua, format_number};
use crate::decode::white_balance::{MIRED_PER_RELATIVE_UNIT, TINT_PER_RELATIVE_UNIT};
use crate::library::lightroom_masks::{self, EXPOSURE_PER_STOP, curve_points};
use crate::library::presets::Preset;
use crate::metadata::xmp::rdf::{self, Node};

const CRS: &str = "http://ns.adobe.com/camera-raw-settings/1.0/";
const MAX_CURVE_POINTS: usize = 16;
const PARAMETRIC: [(&str, &str, f64); 7] = [
    ("ParametricShadows", "shadows", 0.0),
    ("ParametricDarks", "darks", 0.0),
    ("ParametricLights", "lights", 0.0),
    ("ParametricHighlights", "highlights", 0.0),
    ("ParametricShadowSplit", "split1", 25.0),
    ("ParametricMidtoneSplit", "split2", 50.0),
    ("ParametricHighlightSplit", "split3", 75.0),
];

type CurvePoints = Vec<(f64, f64)>;

pub struct Converted {
    pub preset: Preset,
    pub incomplete_masks: Vec<String>,
}

#[derive(Copy, Clone, Debug)]
enum Num {
    I(i64),
    F(f64),
}

fn parse_num(s: &str) -> Option<Num> {
    if let Ok(i) = s.parse::<i64>() {
        Some(Num::I(i))
    } else if let Ok(f) = s.parse::<f64>() {
        Some(Num::F(f))
    } else {
        None
    }
}

fn num_to_json(num: Num) -> Option<Value> {
    match num {
        Num::I(i) => Some(Value::Number(i.into())),
        Num::F(f) => serde_json::Number::from_f64(f).map(Value::Number),
    }
}

fn get_attr_as_f64(attrs: &HashMap<String, String>, key: &str) -> Option<f64> {
    attrs
        .get(key)
        .and_then(|s| s.trim_start_matches('+').parse::<f64>().ok())
}

fn preset_name(settings: &Node) -> Option<String> {
    let name = settings.get("Name")?;
    name.text()
        .or_else(|| name.items().first()?.text())
        .filter(|name| !name.is_empty())
        .map(str::to_string)
}

fn identity_curve() -> CurvePoints {
    vec![(0.0, 0.0), (255.0, 255.0)]
}

fn tone_curve(settings: &Node, curve_name: &str) -> CurvePoints {
    let mut points = settings
        .get(curve_name)
        .map(curve_points)
        .filter(|points| points.len() >= 2)
        .unwrap_or_else(identity_curve);
    if curve_name == "ToneCurvePV2012" {
        const SHADOW_RANGE_END: f64 = 64.0;
        const SHADOW_DAMPEN_START: f64 = 0.8;
        const SHADOW_DAMPEN_END: f64 = 1.0;

        for (x, y) in &mut points {
            if *y > *x && *x < SHADOW_RANGE_END {
                let progress = *x / SHADOW_RANGE_END;
                let dampening_factor =
                    SHADOW_DAMPEN_START + (SHADOW_DAMPEN_END - SHADOW_DAMPEN_START) * progress;
                *y = (*x + (*y - *x) * dampening_factor)
                    .round()
                    .clamp(0.0, 255.0);
            }
        }
    }
    points
}

fn parametric_curve(settings: &Node) -> Option<(Value, CurvePoints)> {
    let values = PARAMETRIC.map(|(field, _, default)| settings.number(field).unwrap_or(default));
    if values[..4].iter().all(|value| *value == 0.0) {
        return None;
    }
    let sliders = parametric_sliders(&values);
    let [shadows, darks, lights, highlights, split1, split2, split3] = values;
    let [s1, s2, s3] = [split1, split2, split3].map(|split| split / 100.0);
    let (low, high) = (s1 / 2.0, (s3 + 1.0) / 2.0);
    let bend = |slider: f64, x: f64| {
        let headroom = if slider >= 0.0 { 1.0 - x } else { x };
        (slider / 100.0 * 1.2).tanh() * 0.35 * headroom.sqrt()
    };
    let points = [
        (0.0, 0.0),
        (low, low + bend(shadows, low)),
        (s1, s1 + (bend(shadows, s1) + bend(darks, s1)) / 2.0),
        (s2, s2 + (bend(darks, s2) + bend(lights, s2)) / 2.0),
        (s3, s3 + (bend(lights, s3) + bend(highlights, s3)) / 2.0),
        (high, high + bend(highlights, high)),
        (1.0, 1.0),
    ];
    let points = points
        .into_iter()
        .map(|(x, y): (f64, f64)| (x * 255.0, y.clamp(0.0, 1.0) * 255.0))
        .collect();
    Some((sliders, points))
}

fn parametric_sliders(values: &[f64; 7]) -> Value {
    let sliders: Map<String, Value> = PARAMETRIC
        .iter()
        .zip(values)
        .map(|((_, key, _), value)| (key.to_string(), json!(value)))
        .chain([
            ("whiteLevel".to_string(), json!(0)),
            ("blackLevel".to_string(), json!(0)),
        ])
        .collect();
    Value::Object(sliders)
}

fn curve_at(points: &[(f64, f64)], x: f64) -> f64 {
    let last = points.len() - 1;
    if x <= points[0].0 {
        return points[0].1;
    }
    if x >= points[last].0 {
        return points[last].1;
    }
    let at = points.partition_point(|point| point.0 < x) - 1;
    let slope =
        |i: usize| (points[i + 1].1 - points[i].1) / (points[i + 1].0 - points[i].0).max(0.001);
    let tangent = |i: usize| {
        if i == 0 {
            slope(0)
        } else if i == last {
            slope(last - 1)
        } else if slope(i - 1) * slope(i) <= 0.0 {
            0.0
        } else {
            (slope(i - 1) + slope(i)) / 2.0
        }
    };
    let (mut start, mut end) = (tangent(at), tangent(at + 1));
    let steepness = (start / slope(at)).hypot(end / slope(at));
    if steepness > 3.0 {
        start *= 3.0 / steepness;
        end *= 3.0 / steepness;
    }
    let ((x0, y0), (x1, y1)) = (points[at], points[at + 1]);
    let width = x1 - x0;
    let t = (x - x0) / width;
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * y0
        + (t3 - 2.0 * t2 + t) * width * start
        + (3.0 * t2 - 2.0 * t3) * y1
        + (t3 - t2) * width * end
}

fn chained(first: &[(f64, f64)], second: &[(f64, f64)]) -> CurvePoints {
    let mut stops: Vec<f64> = first.iter().chain(second).map(|point| point.0).collect();
    stops.sort_by(f64::total_cmp);
    stops.dedup_by(|a, b| (*a - *b).abs() < 1.0);
    if stops.len() > MAX_CURVE_POINTS {
        let step = 255.0 / (MAX_CURVE_POINTS - 1) as f64;
        stops = (0..MAX_CURVE_POINTS).map(|i| i as f64 * step).collect();
    }
    stops
        .into_iter()
        .map(|x| (x, curve_at(second, curve_at(first, x)).clamp(0.0, 255.0)))
        .collect()
}

fn insert_curves(settings: &Node, adjustments: &mut Map<String, Value>) {
    const CHANNELS: [(&str, &str); 4] = [
        ("ToneCurvePV2012", "luma"),
        ("ToneCurvePV2012Red", "red"),
        ("ToneCurvePV2012Green", "green"),
        ("ToneCurvePV2012Blue", "blue"),
    ];
    let parametric = parametric_curve(settings);
    if parametric.is_none()
        && CHANNELS
            .iter()
            .all(|(field, _)| settings.get(field).is_none())
    {
        return;
    }
    let mut curves = CHANNELS.map(|(field, _)| tone_curve(settings, field));
    let has_points = curves.iter().any(|curve| *curve != identity_curve());
    let mut mode = "point";
    if let Some((sliders, bend)) = parametric {
        if has_points {
            curves[0] = chained(&bend, &curves[0]);
        } else {
            mode = "parametric";
            curves[0] = bend;
            let flat = parametric_sliders(&PARAMETRIC.map(|(_, _, default)| default));
            adjustments.insert(
                "parametricCurve".to_string(),
                json!({ "luma": sliders, "red": flat, "green": flat, "blue": flat }),
            );
        }
    }
    let curves: Map<String, Value> = CHANNELS
        .iter()
        .zip(curves)
        .map(|((_, channel), points)| {
            let points = points.iter().map(|(x, y)| json!({ "x": x, "y": y }));
            (channel.to_string(), points.collect())
        })
        .collect();
    if mode == "point" {
        adjustments.insert("pointCurves".to_string(), Value::Object(curves.clone()));
    }
    adjustments.insert("curves".to_string(), Value::Object(curves));
    adjustments.insert("curveMode".to_string(), json!(mode));
}

fn lua_node(value: &Lua) -> Node {
    match value {
        Lua::Nil => Node::Text(String::new()),
        Lua::Bool(flag) => Node::Text(flag.to_string()),
        Lua::Num(number) => Node::Text(format_number(*number)),
        Lua::Str(text) => Node::Text(text.clone()),
        Lua::Table(table) if table.fields.is_empty() => {
            Node::List(table.items.iter().map(lua_node).collect())
        }
        Lua::Table(table) => Node::Struct(
            table
                .fields
                .iter()
                .map(|(key, value)| (key.clone(), lua_node(value)))
                .collect(),
        ),
    }
}

pub fn convert_template_to_preset(template: &str) -> Result<Converted, String> {
    let template = lua_node(&lua::parse(template)?);
    let settings = template
        .get("value")
        .and_then(|value| value.get("settings"))
        .ok_or("The template has no develop settings")?;
    let mut converted = convert_settings(settings)?;
    if let Some(title) = template.get("title").and_then(Node::text) {
        converted.preset.name = title
            .strip_prefix("$$$/")
            .and_then(|key| key.split_once('='))
            .map_or(title, |(_, name)| name)
            .to_string();
    }
    Ok(converted)
}

pub fn convert_xmp_to_preset(xmp_content: &str) -> Result<Converted, String> {
    let settings = rdf::parse(xmp_content)
        .ok_or("The file is not valid XMP")?
        .tree(CRS);
    convert_settings(&settings)
}

fn convert_settings(settings: &Node) -> Result<Converted, String> {
    let Node::Struct(fields) = settings else {
        return Err("The file has no Camera Raw settings".to_string());
    };
    let attrs: HashMap<String, String> = fields
        .iter()
        .filter_map(|(name, value)| Some((name.clone(), value.text()?.to_string())))
        .collect();
    if attrs.is_empty() {
        return Err("The file has no Camera Raw settings".to_string());
    }

    let mut adjustments = Map::new();
    let mut hsl_map = Map::new();
    let mut color_grading_map = Map::new();

    let mappings = vec![
        ("Contrast2012", "contrast"),
        ("Highlights2012", "highlights"),
        ("Whites2012", "whites"),
        ("Blacks2012", "blacks"),
        ("Clarity2012", "clarity"),
        ("Dehaze", "dehaze"),
        ("Vibrance", "vibrance"),
        ("Saturation", "saturation"),
        ("Texture", "structure"),
        ("SharpenRadius", "sharpenRadius"),
        ("SharpenDetail", "sharpenDetail"),
        ("SharpenEdgeMasking", "sharpenMasking"),
        ("LuminanceSmoothing", "lumaNoiseReduction"),
        ("ColorNoiseReduction", "colorNoiseReduction"),
        ("ColorNoiseReductionDetail", "colorNoiseDetail"),
        ("ColorNoiseReductionSmoothness", "colorNoiseSmoothness"),
        ("ChromaticAberrationRedCyan", "chromaticAberrationRedCyan"),
        (
            "ChromaticAberrationBlueYellow",
            "chromaticAberrationBlueYellow",
        ),
        ("PostCropVignetteAmount", "vignetteAmount"),
        ("PostCropVignetteMidpoint", "vignetteMidpoint"),
        ("PostCropVignetteFeather", "vignetteFeather"),
        ("PostCropVignetteRoundness", "vignetteRoundness"),
        ("GrainAmount", "grainAmount"),
        ("GrainSize", "grainSize"),
        ("GrainFrequency", "grainRoughness"),
        ("ColorGradeBlending", "blending"),
    ];

    for (xmp_key, rr_key) in mappings {
        if let Some(raw_val) = attrs.get(xmp_key)
            && let Some(num) = parse_num(raw_val.trim_start_matches('+'))
            && let Some(json_val) = num_to_json(num)
        {
            if rr_key == "blending" {
                color_grading_map.insert(rr_key.to_string(), json_val);
            } else {
                adjustments.insert(rr_key.to_string(), json_val);
            }
        }
    }

    if let Some(exposure) = get_attr_as_f64(&attrs, "Exposure2012") {
        let exposure = (exposure * EXPOSURE_PER_STOP).clamp(-5.0, 5.0);
        adjustments.insert("exposure".to_string(), json!(exposure));
    }

    if let Some(shadows_val) = get_attr_as_f64(&attrs, "Shadows2012") {
        let adjusted_shadows = (shadows_val * 1.5).clamp(-100.0, 100.0);
        adjustments.insert("shadows".to_string(), json!(adjusted_shadows));
    }

    if let Some(sharpness_val) = get_attr_as_f64(&attrs, "Sharpness") {
        let scaled_sharpness = (sharpness_val / 150.0) * 100.0;
        adjustments.insert(
            "sharpness".to_string(),
            json!(scaled_sharpness.clamp(0.0, 100.0)),
        );
    }

    let is_as_shot = attrs.get("WhiteBalance").is_some_and(|v| v == "As Shot");
    if !is_as_shot && let Some(adjusted_k) = get_attr_as_f64(&attrs, "Temperature") {
        const AS_SHOT_DEFAULT: f64 = 5500.0;
        let as_shot_k = get_attr_as_f64(&attrs, "AsShotTemperature").unwrap_or(AS_SHOT_DEFAULT);
        let mired_adjusted = 1_000_000.0 / adjusted_k;
        let mired_as_shot = 1_000_000.0 / as_shot_k;
        let mired_delta = mired_adjusted - mired_as_shot;
        let temp_value = -mired_delta / MIRED_PER_RELATIVE_UNIT;
        adjustments.insert(
            "temperature".to_string(),
            json!(temp_value.clamp(-100.0, 100.0)),
        );
    }

    if !is_as_shot && let Some(tint_val) = get_attr_as_f64(&attrs, "Tint") {
        let scaled_tint = tint_val / TINT_PER_RELATIVE_UNIT;
        adjustments.insert("tint".to_string(), json!(scaled_tint.clamp(-100.0, 100.0)));
    }

    let colors = [
        ("Red", "reds"),
        ("Orange", "oranges"),
        ("Yellow", "yellows"),
        ("Green", "greens"),
        ("Aqua", "aquas"),
        ("Blue", "blues"),
        ("Purple", "purples"),
        ("Magenta", "magentas"),
    ];
    for (src, dst) in colors {
        let mut color_map = Map::new();
        if let Some(raw) = attrs.get(&format!("HueAdjustment{}", src))
            && let Some(num) = parse_num(raw.trim_start_matches('+'))
            && let Some(Value::Number(n)) = num_to_json(num)
            && let Some(val_f64) = n.as_f64()
        {
            let adjusted_hue = val_f64 * 0.75;
            color_map.insert("hue".to_string(), json!(adjusted_hue));
        }
        if let Some(raw) = attrs.get(&format!("SaturationAdjustment{}", src))
            && let Some(num) = parse_num(raw.trim_start_matches('+'))
            && let Some(json_val) = num_to_json(num)
        {
            color_map.insert("saturation".to_string(), json_val);
        }
        if let Some(raw) = attrs.get(&format!("LuminanceAdjustment{}", src))
            && let Some(num) = parse_num(raw.trim_start_matches('+'))
            && let Some(json_val) = num_to_json(num)
        {
            color_map.insert("luminance".to_string(), json_val);
        }
        if !color_map.is_empty() {
            hsl_map.insert(dst.to_string(), Value::Object(color_map));
        }
    }
    if !hsl_map.is_empty() {
        adjustments.insert("hsl".to_string(), Value::Object(hsl_map));
    }

    let grayscale = attrs
        .get("ConvertToGrayscale")
        .map(|v| v.eq_ignore_ascii_case("true"));
    if let Some(is_monochrome) = grayscale {
        adjustments.insert("monochromeEnabled".to_string(), json!(is_monochrome));
    }
    if grayscale == Some(true) {
        let mut mix_map = Map::new();
        for (src, dst) in colors {
            if let Some(val) = get_attr_as_f64(&attrs, &format!("GrayMixer{}", src)) {
                mix_map.insert(dst.to_string(), json!(val.clamp(-100.0, 100.0)));
            }
        }
        if !mix_map.is_empty() {
            adjustments.insert("monochromeMix".to_string(), Value::Object(mix_map));
        }

        let mut toning_map = Map::new();
        for (xmp_key, rr_key) in [
            ("SplitToningShadowHue", "shadowHue"),
            ("SplitToningShadowSaturation", "shadowSaturation"),
            ("SplitToningHighlightHue", "highlightHue"),
            ("SplitToningHighlightSaturation", "highlightSaturation"),
            ("SplitToningBalance", "balance"),
        ] {
            if let Some(val) = get_attr_as_f64(&attrs, xmp_key) {
                toning_map.insert(rr_key.to_string(), json!(val));
            }
        }
        if !toning_map.is_empty() {
            adjustments.insert("monochromeToning".to_string(), Value::Object(toning_map));
        }
    }

    let mut shadows_map = Map::new();
    let mut midtones_map = Map::new();
    let mut highlights_map = Map::new();
    let mut global_map = Map::new();
    if let Some(raw) = attrs.get("SplitToningShadowHue")
        && let Some(num) = parse_num(raw)
        && let Some(json_val) = num_to_json(num)
    {
        shadows_map.insert("hue".to_string(), json_val);
    }
    if let Some(raw) = attrs.get("ColorGradeMidtoneHue")
        && let Some(num) = parse_num(raw)
        && let Some(json_val) = num_to_json(num)
    {
        midtones_map.insert("hue".to_string(), json_val);
    }
    if let Some(raw) = attrs.get("SplitToningHighlightHue")
        && let Some(num) = parse_num(raw)
        && let Some(json_val) = num_to_json(num)
    {
        highlights_map.insert("hue".to_string(), json_val);
    }
    if let Some(raw) = attrs.get("SplitToningShadowSaturation")
        && let Some(num) = parse_num(raw)
        && let Some(json_val) = num_to_json(num)
    {
        shadows_map.insert("saturation".to_string(), json_val);
    }
    if let Some(raw) = attrs.get("ColorGradeMidtoneSat")
        && let Some(num) = parse_num(raw)
        && let Some(json_val) = num_to_json(num)
    {
        midtones_map.insert("saturation".to_string(), json_val);
    }
    if let Some(raw) = attrs.get("SplitToningHighlightSaturation")
        && let Some(num) = parse_num(raw)
        && let Some(json_val) = num_to_json(num)
    {
        highlights_map.insert("saturation".to_string(), json_val);
    }
    if let Some(raw) = attrs.get("ColorGradeShadowLum")
        && let Some(num) = parse_num(raw)
        && let Some(json_val) = num_to_json(num)
    {
        shadows_map.insert("luminance".to_string(), json_val);
    }
    if let Some(raw) = attrs.get("ColorGradeMidtoneLum")
        && let Some(num) = parse_num(raw)
        && let Some(json_val) = num_to_json(num)
    {
        midtones_map.insert("luminance".to_string(), json_val);
    }
    if let Some(raw) = attrs.get("ColorGradeHighlightLum")
        && let Some(num) = parse_num(raw)
        && let Some(json_val) = num_to_json(num)
    {
        highlights_map.insert("luminance".to_string(), json_val);
    }
    if let Some(raw) = attrs.get("ColorGradeGlobalHue")
        && let Some(num) = parse_num(raw)
        && let Some(json_val) = num_to_json(num)
    {
        global_map.insert("hue".to_string(), json_val);
    }
    if let Some(raw) = attrs.get("ColorGradeGlobalSat")
        && let Some(num) = parse_num(raw)
        && let Some(json_val) = num_to_json(num)
    {
        global_map.insert("saturation".to_string(), json_val);
    }
    if let Some(raw) = attrs.get("ColorGradeGlobalLum")
        && let Some(num) = parse_num(raw)
        && let Some(json_val) = num_to_json(num)
    {
        global_map.insert("luminance".to_string(), json_val);
    }
    if let Some(raw) = attrs.get("SplitToningBalance")
        && let Some(num) = parse_num(raw)
        && let Some(json_val) = num_to_json(num)
    {
        color_grading_map.insert("balance".to_string(), json_val);
    }
    if !shadows_map.is_empty() {
        color_grading_map.insert("shadows".to_string(), Value::Object(shadows_map));
    }
    if !midtones_map.is_empty() {
        color_grading_map.insert("midtones".to_string(), Value::Object(midtones_map));
    }
    if !highlights_map.is_empty() {
        color_grading_map.insert("highlights".to_string(), Value::Object(highlights_map));
    }
    if !global_map.is_empty() {
        color_grading_map.insert("global".to_string(), Value::Object(global_map));
    }
    if !color_grading_map.is_empty() {
        adjustments.insert("colorGrading".to_string(), Value::Object(color_grading_map));
    }

    insert_curves(settings, &mut adjustments);

    let masks = lightroom_masks::convert(settings);
    let has_masks = !masks.containers.is_empty();
    if has_masks {
        adjustments.insert("masks".to_string(), Value::Array(masks.containers));
    }

    Ok(Converted {
        preset: Preset {
            id: Uuid::new_v4().to_string(),
            name: preset_name(settings).unwrap_or_else(|| "Imported Preset".to_string()),
            adjustments: Value::Object(adjustments),
            include_masks: Some(has_masks),
            include_crop_transform: Some(false),
            preset_type: Some("style".to_string()),
        },
        incomplete_masks: masks.incomplete,
    })
}
