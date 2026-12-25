import {globSync, readFileSync, renameSync, writeFileSync} from 'node:fs'
import {createRequire} from 'node:module'
import {extname, join, resolve} from 'node:path'

const [appPath, galleryPath] = process.argv.slice(2)
if (!appPath || !galleryPath) {
  throw new Error('Usage: node prepare-assets.mjs <social-app> <asset-cache>')
}

const app = resolve(appPath)
const gallery = resolve(galleryPath)
const require = createRequire(join(app, 'package.json'))
const sharp = require('sharp')

async function replaceRasters(files, render) {
  for (const file of files) {
    const original = join(app, file)
    const {width, height} = await sharp(original).metadata()
    const image = await render(file, width, height)
    const fmt = extname(file).slice(1).toLowerCase()
    await image.toFormat(fmt, fmt === 'avif' ? {quality: 60} : undefined).toFile(original + '.new')
    renameSync(original + '.new', original)
  }
}

await replaceRasters([
  ...globSync('assets/illustrations/*.{avif,webp}', {cwd: app}),
  ...globSync('assets/images/**/*.{avif,webp,png,jpg}', {cwd: app}),
], async (file, originalWidth, originalHeight) => {
  const scale = Math.min(1, 1440 / Math.max(originalWidth, originalHeight))
  const width = Math.max(1, Math.round(originalWidth * scale))
  const height = Math.max(1, Math.round(originalHeight * scale))
  const splash = file.startsWith('assets/illustrations/')
  const dark = /dark|dim/.test(file)
  const darkBg = file.includes('dim') ? '#1F2937' : '#151D28'
  const background = dark ? darkBg : '#F5F5F7'
  let image = sharp({create: {width, height, channels: 4, background}})
  if (file.includes('chat-desktop-bg') || file.includes('chat-mobile-bg')) return image

  const name = splash ? 'reading' : /verification|selfie/.test(file) ? 'selfie'
    : /invite|friends|groupchats/.test(file) ? 'loving'
      : /welcome|bookmarks|value_prop_1/.test(file) ? 'reading'
        : /announcement|value_prop_2/.test(file) ? 'unboxing' : 'strolling'
  let illustration = readFileSync(join(gallery, 'doodles', name + '.svg'), 'utf8')
  if (dark) {
    illustration = illustration
      .replaceAll('#000000', '#E5E7EB')
      .replaceAll('#FFFFFF', '#6B7280')
      .replaceAll('#FF5678', '#9CA3AF')
  } else {
    illustration = illustration.replaceAll('#FF5678', '#6B7280')
  }
  const artWidth = Math.max(1, Math.round(width * (splash ? 0.90 : 0.76)))
  const artHeight = Math.max(1, Math.round(height * (splash ? 0.55 : 0.86)))
  const art = await sharp(Buffer.from(illustration))
    .resize(artWidth, artHeight, {fit: 'inside'}).png().toBuffer()
  image = image.composite([{input: art, gravity: 'centre'}])
  return image
})

function update(file, change) {
  const path = join(app, file)
  const source = readFileSync(path, 'utf8')
  const modified = change(source)
  if (source === modified) console.warn('No change made in ' + file)
  writeFileSync(path, modified)
}

update('app.config.js', source => source
  .replace("name: 'Bluesky'", "name: 'Open Campus'")
  .replace("slug: 'bluesky'", "slug: 'open-campus'")
  .replace("scheme: 'bluesky'", "scheme: 'opencampus'")
  .replace("      owner: 'blueskysocial',\n", '')
  .replace("package: 'xyz.blueskyweb.app'", "package: 'md.oak.opencampus'")
  .replace(/\n          \{\n            action: 'VIEW',[\s\S]+?\n          \},\n          \.\.\.\(campusLinkHost/, '\n          ...(campusLinkHost')
  .replace("          projectId: '55bd077a-d905-4184-9c7f-94789ba0f302',\n", '')
  .replaceAll('Trending on Bluesky', 'Trending on Open Campus')
  .replaceAll('talking about on Bluesky', 'talking about on Open Campus'))

for (const file of [
  'src/lib/routes/linking.ts',
  'src/lib/parseLinkingUrl.ts',
  'modules/expo-receive-android-intents/android/src/main/java/xyz/blueskyweb/app/exporeceiveandroidintents/ExpoReceiveAndroidIntentsModule.kt',
]) {
  update(file, source => source.replaceAll('bluesky://', 'opencampus://'))
}
for (const file of [
  'src/features/trendingWidget/TrendingTopicsWidget.android.tsx',
  'src/features/trendingWidget/Sync.native.tsx',
  'src/view/com/auth/NativeSplashScreen.tsx',
]) {
  update(file, source => source.replaceAll('Bluesky', 'Open Campus'))
}
console.log('Prepared Android release artwork from Open Doodles')
