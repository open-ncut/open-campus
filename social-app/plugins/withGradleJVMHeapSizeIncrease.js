const {withGradleProperties} = require('expo/config-plugins')

function setGradlePropertiesValue(config, key, value) {
  return withGradleProperties(config, exportedConfig => {
    const keyIdx = exportedConfig.modResults.findIndex(
      item => item.type === 'property' && item.key === key,
    )
    if (keyIdx >= 0) {
      exportedConfig.modResults.splice(keyIdx, 1, {
        type: 'property',
        key,
        value,
      })
    } else {
      exportedConfig.modResults.push({
        type: 'property',
        key,
        value,
      })
    }

    return exportedConfig
  })
}

module.exports = function withGradleJVMHeapSizeIncrease(config) {
  // React Native and Hermes are built from source on Android. Keep the daemon
  // heap large enough for that, and turn on parallel execution and the build
  // cache for builds started outside `expo run:android` (Android Studio,
  // `./gradlew`) too. The CLI already passes `--build-cache` and
  // `--configure-on-demand`.
  const properties = {
    'org.gradle.jvmargs': '-Xmx4096m -XX:MaxMetaspaceSize=1024m',
    'org.gradle.parallel': 'true',
    'org.gradle.caching': 'true',
  }

  for (const [key, value] of Object.entries(properties)) {
    config = setGradlePropertiesValue(config, key, value)
  }

  return config
}
