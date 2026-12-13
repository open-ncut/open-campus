const {withProjectBuildGradle} = require('expo/config-plugins')

const jitpackRepository = "maven { url 'https://www.jitpack.io' }"
const removedMarker =
  '// Jitpack repository removed by withAndroidNoJitpackPlugin'

module.exports = function withAndroidNoJitpackPlugin(config) {
  return withProjectBuildGradle(config, config => {
    if (config.modResults.contents.includes(removedMarker)) {
      // Incremental prebuilds (`expo prebuild --no-clean`) see the output of
      // the previous run. The repository is already gone, so there is nothing
      // left to remove.
      return config
    }
    if (!config.modResults.contents.includes(jitpackRepository)) {
      throw Error(
        'Expected to find the jitpack string in the config. ' +
          'You MUST verify whether it was actually removed upstream, ' +
          'or if the format has changed and this plugin no longer recognizes it.',
      )
    }
    config.modResults.contents = config.modResults.contents.replaceAll(
      jitpackRepository,
      removedMarker,
    )
    return config
  })
}
