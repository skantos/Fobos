use crate::catalog::importers::lightroom::{ORIENTATIONS, orient};
use crate::metadata::xmp::rdf::Node;
use serde_json::{Map, Value, json};
use uuid::Uuid;

pub const CORRECTIONS: [&str; 4] = [
    "MaskGroupBasedCorrections",
    "GradientBasedCorrections",
    "CircularGradientBasedCorrections",
    "PaintBasedCorrections",
];
const GEOMETRY: &str = "lightroom";
const RADIUS_STEP: f64 = 0.1;
const DAB_FLOW: f64 = 0.1284;
pub const EXPOSURE_PER_STOP: f64 = 0.8;

const SLIDERS: [(&str, &str, f64, f64); 15] = [
    (
        "LocalExposure2012",
        "exposure",
        4.0 * EXPOSURE_PER_STOP,
        5.0,
    ),
    ("LocalContrast2012", "contrast", 100.0, 100.0),
    ("LocalHighlights2012", "highlights", 100.0, 100.0),
    ("LocalShadows2012", "shadows", 150.0, 100.0),
    ("LocalWhites2012", "whites", 100.0, 100.0),
    ("LocalBlacks2012", "blacks", 100.0, 100.0),
    ("LocalClarity2012", "clarity", 100.0, 100.0),
    ("LocalTexture", "structure", 100.0, 100.0),
    ("LocalDehaze", "dehaze", 100.0, 100.0),
    ("LocalTemperature", "temperature", 100.0, 100.0),
    ("LocalTint", "tint", 100.0, 100.0),
    ("LocalHue", "hue", 180.0, 180.0),
    ("LocalSaturation", "saturation", 100.0, 100.0),
    ("LocalSharpness", "sharpness", 200.0 / 3.0, 100.0),
    ("LocalLuminanceNoise", "lumaNoiseReduction", 100.0, 100.0),
];

const CURVES: [(&str, &str); 4] = [
    ("MainCurve", "luma"),
    ("RedCurve", "red"),
    ("GreenCurve", "green"),
    ("BlueCurve", "blue"),
];

pub struct Masks {
    pub containers: Vec<Value>,
    pub incomplete: Vec<String>,
}

struct Part {
    kind: &'static str,
    parameters: Value,
    inverted: bool,
}

impl Part {
    fn new(kind: &'static str, parameters: Value) -> Self {
        Self {
            kind,
            parameters,
            inverted: false,
        }
    }

    fn inverted(self, inverted: bool) -> Self {
        Self { inverted, ..self }
    }
}

pub fn curve_points(node: &Node) -> Vec<(f64, f64)> {
    let numbers: Vec<f64> = node
        .items()
        .iter()
        .filter_map(Node::text)
        .flat_map(|entry| entry.split(','))
        .filter_map(|number| number.trim().parse().ok())
        .filter(|number: &f64| number.is_finite())
        .collect();
    let (pairs, _) = numbers.as_chunks::<2>();
    pairs.iter().map(|&[x, y]| (x, y)).collect()
}

fn adjustments(correction: &Node, strength: f64) -> Value {
    let mut out = Map::new();
    for (field, key, scale, limit) in SLIDERS {
        if let Some(value) = correction.number(field).filter(|value| *value != 0.0) {
            let value = (value * scale * strength).clamp(-limit, limit);
            out.insert(key.into(), json!(value));
        }
    }

    let grade = |range: &str| {
        let part = |name: &str| {
            correction
                .number(&format!("LocalColorGrade{range}{name}"))
                .unwrap_or(0.0)
        };
        [part("Hue"), part("Sat"), part("Lum")]
    };
    let mut global = grade("Global");
    let tint = correction.number("LocalToningSaturation").unwrap_or(0.0);
    if tint > 0.0 {
        global[0] = correction.number("LocalToningHue").unwrap_or(0.0);
        global[1] = tint * 100.0;
    }
    let ranges = [
        ("shadows", grade("Shadow")),
        ("midtones", grade("Midtone")),
        ("highlights", grade("Highlight")),
        ("global", global),
    ];
    if ranges
        .iter()
        .any(|(_, [_, saturation, luminance])| *saturation != 0.0 || *luminance != 0.0)
    {
        let mut grading: Map<String, Value> = ranges
            .into_iter()
            .map(|(name, [hue, saturation, luminance])| {
                let wheel = json!({
                    "hue": hue,
                    "saturation": (saturation * strength).clamp(0.0, 100.0),
                    "luminance": (luminance * strength).clamp(-100.0, 100.0),
                });
                (name.to_string(), wheel)
            })
            .collect();
        for (field, key, default) in [
            ("LocalColorGradeBlending", "blending", 50.0),
            ("LocalColorGradeBalance", "balance", 0.0),
        ] {
            grading.insert(
                key.into(),
                json!(correction.number(field).unwrap_or(default)),
            );
        }
        out.insert("colorGrading".into(), Value::Object(grading));
    }

    let curves: Map<String, Value> = CURVES
        .into_iter()
        .map(|(field, channel)| {
            let points = correction
                .get(field)
                .map(curve_points)
                .filter(|points| points.len() >= 2)
                .unwrap_or_else(|| vec![(0.0, 0.0), (255.0, 255.0)]);
            let points = points.iter().map(|(x, y)| json!({ "x": x, "y": y }));
            (channel.to_string(), points.collect())
        })
        .collect();
    if CURVES
        .iter()
        .any(|(field, _)| correction.get(field).is_some())
    {
        out.insert("curves".into(), Value::Object(curves.clone()));
        out.insert("pointCurves".into(), Value::Object(curves));
    }
    Value::Object(out)
}
fn stroke_flow(density: f64, flow: f64, points: &[(f64, f64)], diameter: f64) -> f64 {
    let dab = density * DAB_FLOW * flow / (1.0 - flow + DAB_FLOW * flow);
    let length: f64 = points
        .windows(2)
        .map(|pair| (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1))
        .sum();
    let dabs = points.len() as f64;
    let overlap = if length > 0.0 {
        (diameter * (dabs - 1.0) / length).clamp(1.0, dabs)
    } else {
        dabs
    };
    (1.0 - (1.0 - dab).powf(overlap)) * 100.0
}

fn erases(paint: &Node) -> bool {
    paint.number("MaskValue") == Some(0.0)
}

fn strokes(paint: &Node, tool: &str, lines: &mut Vec<Value>) {
    let value = paint.number("MaskValue").unwrap_or(1.0);
    let mut radius = paint.number("Radius").unwrap_or(0.0);
    let mut flow = paint.number("Flow").unwrap_or(1.0);
    let mut hardness = paint.number("CenterWeight").unwrap_or(0.0);
    let mut drawn_radius = radius;
    let mut points: Vec<(f64, f64)> = Vec::new();

    let mut finish = |points: &[(f64, f64)], radius: f64, flow: f64, hardness: f64| {
        if points.is_empty() || radius <= 0.0 {
            return;
        }
        lines.push(json!({
            "tool": tool,
            "brushSize": 2.0 * radius,
            "feather": (1.0 - hardness).clamp(0.0, 1.0),
            "flow": flow.clamp(0.0, 1.0),
            "density": if value > 0.0 { value.min(1.0) } else { 1.0 },
            "points": points
                .iter()
                .map(|(x, y)| json!({ "x": x, "y": y }))
                .collect::<Vec<_>>(),
        }));
    };

    for dab in paint.list("Dabs").iter().filter_map(Node::text) {
        let mut tokens = dab.split_whitespace();
        let command = tokens.next();
        let numbers: Vec<f64> = tokens.filter_map(|token| token.parse().ok()).collect();
        match (command, numbers.as_slice()) {
            (Some("d" | "M"), [x, y, ..]) => {
                if (radius - drawn_radius).abs() > drawn_radius * RADIUS_STEP {
                    finish(&points, drawn_radius, flow, hardness);
                    points = points.last().copied().into_iter().collect();
                    drawn_radius = radius;
                }
                points.push((*x, *y));
            }
            (Some("r"), [value, ..]) => radius = *value,
            (Some(state @ ("f" | "h")), [value, ..]) => {
                finish(&points, drawn_radius, flow, hardness);
                points = points.last().copied().into_iter().collect();
                if state == "f" {
                    flow = *value;
                } else {
                    hardness = *value;
                }
            }
            _ => {}
        }
    }
    finish(&points, drawn_radius, flow, hardness);
}

fn brush(paints: &[&Node], can_erase: bool) -> Option<Part> {
    let mut lines = Vec::new();
    for paint in paints {
        let tool = if can_erase && erases(paint) {
            "eraser"
        } else {
            "brush"
        };
        strokes(paint, tool, &mut lines);
    }
    (!lines.is_empty())
        .then(|| Part::new("flow", json!({ "lines": lines, "flow": 100, GEOMETRY: {} })))
}

fn linear(mask: &Node) -> Option<Part> {
    let ends = json!({
        "fullX": mask.number("FullX")?,
        "fullY": mask.number("FullY")?,
        "zeroX": mask.number("ZeroX")?,
        "zeroY": mask.number("ZeroY")?,
    });
    Some(Part::new("linear", json!({ GEOMETRY: ends })))
}

fn radial(mask: &Node, group: &str) -> Option<Part> {
    let grouped = group == CORRECTIONS[0];
    let current = mask.number("Version").is_some_and(|version| version >= 2.0);
    let flipped = mask.flag("Flipped");
    let inside = if grouped {
        !current || flipped.unwrap_or(true)
    } else {
        flipped.unwrap_or(false)
    };
    let feather = mask.number("Feather").unwrap_or(50.0) / 100.0;
    let feather = if grouped && !current {
        feather / 2.0
    } else {
        feather
    };
    let corners = json!({
        "left": mask.number("Left")?,
        "top": mask.number("Top")?,
        "right": mask.number("Right")?,
        "bottom": mask.number("Bottom")?,
        "angle": mask.number("Angle").unwrap_or(0.0),
    });
    let parameters = json!({ "feather": feather.clamp(0.0, 1.0), GEOMETRY: corners });
    Some(Part::new("radial", parameters).inverted(!inside))
}

fn text(prompt: &str) -> Part {
    let parameters = json!({ "maskDataBase64": null, "prompt": prompt, "grow": 0, "feather": 0 });
    Part::new("ai-text", parameters)
}

fn selection(mask: &Node) -> Option<Part> {
    let blank = || json!({ "maskDataBase64": null, "grow": 0, "feather": 0 });
    let category = mask
        .number("MaskSubCategoryID")
        .map_or(0, |category| category as u32);
    let face = |part: &str| {
        let parameters =
            json!({ "maskDataBase64": null, "parts": [part], "grow": 0, "feather": 0 });
        Part::new("ai-face", parameters)
    };
    match mask.number("MaskSubType")? as u32 {
        1 => Some(Part::new("ai-foreground", blank())),
        2 => Some(Part::new("ai-sky", blank())),
        3 => Some(match category {
            2 => face("faceSkin"),
            3 => face("iris"),
            4 => face("bodySkin"),
            5 => face("hair"),
            6 => face("lips"),
            7 => text("beard"),
            8 => face("eyeWhites"),
            9 => face("eyebrows"),
            11 => text("clothes"),
            12 => face("teeth"),
            _ => text("person"),
        }),
        0 => match category {
            50001 => Some(text("building")),
            50002 => Some(text("mountain")),
            50003 => Some(text("road")),
            50004 => Some(text("ground")),
            50005 => Some(text("vegetation")),
            50006 => Some(Part::new("ai-sky", blank())),
            50007 => Some(text("water")),
            50008 => Some(text("snow")),
            _ => None,
        },
        _ => None,
    }
}

fn luminance(range: &Node) -> Option<Part> {
    if range.number("Type")? != 2.0 {
        return None;
    }
    let limits: Vec<f64> = range
        .get("LumRange")
        .and_then(Node::text)
        .into_iter()
        .flat_map(str::split_whitespace)
        .filter_map(|number| number.parse().ok())
        .collect();
    let (low, high, falloff) = match limits.as_slice() {
        [from, low, high, to] => (*low, *high, (low - from).max(to - high)),
        _ => {
            let smoothness = range.number("LumFeather").unwrap_or(0.5) * 0.2;
            (
                range.number("LumMin").unwrap_or(0.0),
                range.number("LumMax").unwrap_or(1.0),
                smoothness,
            )
        }
    };
    let parameters = json!({
        "targetX": -10000,
        "targetY": -10000,
        "span": [low, high],
        "tolerance": (falloff * 100.0).clamp(1.0, 100.0),
        "grow": 0,
        "feather": 0,
        "rotation": 0,
        "flipHorizontal": false,
        "flipVertical": false,
        "orientationSteps": 0,
    });
    Some(Part::new("luminance", parameters))
}

fn mode_of(mask: &Node) -> (&'static str, bool) {
    let inverted = mask.flag("MaskInverted").unwrap_or(false);
    match mask.number("MaskBlendMode").unwrap_or(0.0) as u32 {
        1 if inverted => ("intersect", false),
        1 => ("subtractive", false),
        2 => ("intersect", inverted),
        _ => ("additive", inverted),
    }
}

fn is_paint(mask: &Node) -> bool {
    mask.get("What").and_then(Node::text) == Some("Mask/Paint")
}

fn sub_mask(part: Part, name: Option<&str>, mode: &str, inverted: bool, opacity: f64) -> Value {
    let mut out = json!({
        "id": Uuid::new_v4().to_string(),
        "type": part.kind,
        "visible": true,
        "invert": part.inverted != inverted,
        "opacity": opacity,
        "mode": mode,
        "parameters": part.parameters,
    });
    if let Some(name) = name.filter(|name| !name.is_empty()) {
        out["name"] = json!(name);
    }
    out
}

fn sub_masks(correction: &Node, group: &str) -> (Vec<Value>, bool) {
    let mut out: Vec<Value> = Vec::new();
    let mut complete = true;
    let mut masks = correction
        .list("CorrectionMasks")
        .iter()
        .filter(|mask| mask.flag("MaskActive") != Some(false))
        .peekable();
    while let Some(mask) = masks.next() {
        let listed = mode_of(mask);
        let first = out.is_empty();
        let own_eraser = first && listed.0 == "additive";
        let (mode, inverted) = match listed {
            ("additive", inverted) if !first && is_paint(mask) && erases(mask) => {
                ("subtractive", inverted)
            }
            ("intersect", inverted) if first => ("additive", inverted),
            listed => listed,
        };
        let value = mask.number("MaskValue").unwrap_or(1.0);
        let part = match mask.get("What").and_then(Node::text).unwrap_or_default() {
            "Mask/Gradient" => linear(mask),
            "Mask/CircularGradient" => radial(mask, group),
            "Mask/Image" => selection(mask),
            "Mask/RangeMask" => luminance(mask.get("CorrectionRangeMask").unwrap_or(mask)),
            "Mask/Aggregate" => brush(&mask.list("Masks").iter().collect::<Vec<_>>(), true),
            "Mask/Paint" => {
                let mut paints = vec![mask];
                while let Some(next) = masks.next_if(|next| {
                    is_paint(next)
                        && mode_of(next) == listed
                        && (own_eraser || erases(next) == erases(mask))
                }) {
                    paints.push(next);
                }
                brush(&paints, own_eraser)
            }
            _ => None,
        };
        let Some(part) = part else {
            complete = false;
            continue;
        };
        let opacity = if mode == "additive" && !is_paint(mask) && value > 0.0 {
            value.min(1.0) * 100.0
        } else {
            100.0
        };
        let name = mask.get("MaskName").and_then(Node::text);
        out.push(sub_mask(part, name, mode, inverted, opacity));
    }
    if let Some(range) = correction.get("CorrectionRangeMask")
        && range.number("Type").is_some_and(|kind| kind != 0.0)
    {
        match luminance(range) {
            Some(part) => out.push(sub_mask(part, None, "intersect", false, 100.0)),
            None => complete = false,
        }
    }
    (out, complete)
}

pub fn convert(settings: &Node) -> Masks {
    let mut masks = Masks {
        containers: Vec::new(),
        incomplete: Vec::new(),
    };
    for group in CORRECTIONS {
        for correction in settings.list(group) {
            let name = correction
                .get("CorrectionName")
                .and_then(Node::text)
                .filter(|name| !name.is_empty())
                .map_or_else(
                    || format!("Mask {}", masks.containers.len() + 1),
                    str::to_string,
                );
            let (sub_masks, complete) = sub_masks(correction, group);
            if !complete {
                masks.incomplete.push(name.clone());
            }
            if sub_masks.is_empty() {
                continue;
            }
            let amount = correction.number("CorrectionAmount").unwrap_or(1.0);
            masks.containers.push(json!({
                "id": Uuid::new_v4().to_string(),
                "name": name,
                "visible": correction.flag("CorrectionActive") != Some(false),
                "invert": false,
                "opacity": amount.clamp(0.0, 1.0) * 100.0,
                "adjustments": adjustments(correction, amount.max(1.0)),
                "subMasks": sub_masks,
            }));
        }
    }
    masks
}

pub fn from_sensor(containers: &mut Value, orientation: u16) {
    let sub_masks = containers
        .as_array_mut()
        .into_iter()
        .flatten()
        .filter_map(|container| container["subMasks"].as_array_mut())
        .flatten();
    for sub_mask in sub_masks {
        if let Some(parameters) = sub_mask["parameters"].as_object_mut()
            && let Some(geometry) = parameters.get_mut(GEOMETRY)
        {
            geometry["orientation"] = json!(orientation);
            parameters.insert("anchor".into(), json!({}));
        }
    }
}

pub fn is_unplaced(parameters: &Map<String, Value>) -> bool {
    parameters.contains_key(GEOMETRY)
}

pub fn place(kind: &str, parameters: &mut Map<String, Value>, size: (u32, u32)) {
    let Some(geometry) = parameters.remove(GEOMETRY) else {
        return;
    };
    let read = |key: &str| geometry[key].as_f64().unwrap_or(0.0);
    let (width, height) = (f64::from(size.0), f64::from(size.1));
    let turn = geometry["orientation"]
        .as_u64()
        .and_then(|code| ORIENTATIONS.get((code as usize).wrapping_sub(1)))
        .copied()
        .unwrap_or(ORIENTATIONS[0]);
    let sensor = if turn[0] == 0 {
        (height, width)
    } else {
        (width, height)
    };
    let point = |u: f64, v: f64| {
        let (x, y) = orient(turn, ((u - 0.5) * sensor.0, (v - 0.5) * sensor.1));
        (x + width / 2.0, y + height / 2.0)
    };

    match kind {
        "linear" => {
            let full = point(read("fullX"), read("fullY"));
            let zero = point(read("zeroX"), read("zeroY"));
            let (dx, dy) = (zero.0 - full.0, zero.1 - full.1);
            let length = dx.hypot(dy).max(1.0);
            let reach = width.min(height) / 4.0 / length;
            let middle = ((full.0 + zero.0) / 2.0, (full.1 + zero.1) / 2.0);
            parameters.insert("startX".into(), json!(middle.0 - dy * reach));
            parameters.insert("startY".into(), json!(middle.1 + dx * reach));
            parameters.insert("endX".into(), json!(middle.0 + dy * reach));
            parameters.insert("endY".into(), json!(middle.1 - dx * reach));
            parameters.insert("range".into(), json!(length / 2.0));
        }
        "radial" => {
            let (left, top) = (read("left"), read("top"));
            let (right, bottom) = (read("right"), read("bottom"));
            let (x, y) = (
                (right - left) / 2.0 * sensor.0,
                (bottom - top) / 2.0 * sensor.1,
            );
            let (sin, cos) = read("angle").to_radians().sin_cos();
            let axis = orient(turn, (cos, sin));
            let center = point((left + right) / 2.0, (top + bottom) / 2.0);
            parameters.insert("centerX".into(), json!(center.0));
            parameters.insert("centerY".into(), json!(center.1));
            parameters.insert("radiusX".into(), json!((x * cos + y * sin).abs()));
            parameters.insert("radiusY".into(), json!((y * cos - x * sin).abs()));
            parameters.insert("rotation".into(), json!(axis.1.atan2(axis.0).to_degrees()));
        }
        _ => {
            let lines = parameters
                .get_mut("lines")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten();
            for line in lines.filter_map(Value::as_object_mut) {
                let number = |value: Option<&Value>| value.and_then(Value::as_f64).unwrap_or(0.0);
                let diameter = number(line.get("brushSize")) * sensor.0;
                let density = number(line.remove("density").as_ref());
                let points: Vec<(f64, f64)> = line
                    .get("points")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|dab| point(number(dab.get("x")), number(dab.get("y"))))
                    .collect();
                let flow = stroke_flow(density, number(line.get("flow")), &points, diameter);
                line.insert("brushSize".into(), json!(diameter));
                line.insert("flow".into(), json!(flow));
                line.insert(
                    "points".into(),
                    points
                        .iter()
                        .map(|(x, y)| json!({ "x": x, "y": y }))
                        .collect(),
                );
            }
        }
    }
}
