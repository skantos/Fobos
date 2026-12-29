return {
  LrSdkVersion = 10.0,
  LrSdkMinimumVersion = 10.0,
  LrToolkitIdentifier = 'io.github.skantos.fobos.sync',
  LrPluginName = 'Fobos Sync',
  LrPluginInfoUrl = 'https://github.com/skantos/Fobos',
  LrForceInitPlugin = true,
  LrInitPlugin = 'Init.lua',
  LrEnablePlugin = 'Init.lua',
  LrShutdownPlugin = 'Shutdown.lua',
  LrDisablePlugin = 'Shutdown.lua',
  LrPluginInfoProvider = 'PluginInfoProvider.lua',
  LrLibraryMenuItems = {
    {
      title = 'Sync from Fobos',
      file = 'SyncMenuItem.lua',
    },
  },
  VERSION = { major = 1, minor = 0, revision = 1, build = 1 },
}
