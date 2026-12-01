import {globSync, readFileSync, renameSync, writeFileSync} from 'node:fs'
import {createRequire} from 'node:module'
import {basename, extname, join, resolve} from 'node:path'

const [appPath, galleryPath] = process.argv.slice(2)
if (!appPath || !galleryPath) {
  throw new Error('Usage: node prepare-android-assets.mjs <social-app> <asset-cache>')
}

const app = resolve(appPath)
const gallery = resolve(galleryPath)
const require = createRequire(join(app, 'package.json'))
const sharp = require('sharp')
const aliases = new Map(
  readFileSync(new URL('./android-icon-aliases.txt', import.meta.url), 'utf8')
    .trim()
    .split('\n')
    .map(line => line.trim().split(/\s+/)),
)

function sourceIcon(name, weight = 'regular') {
  const suffix = weight === 'regular' ? '' : '-' + weight
  return readFileSync(join(gallery, 'phosphor/assets', weight, name + suffix + '.svg'), 'utf8')
}

function pathData(name, weight = 'fill') {
  const parts = [...sourceIcon(name, weight).matchAll(/<path d="([^"]+)"/g)]
  if (!parts.length) throw new Error('No path data for Phosphor ' + name)
  return parts.map(match => match[1]).join(' ')
}

const brandIcons = {
  AndroidLogo: 'device-mobile',
  AppleLogo: 'device-mobile',
  Attie_Filled_Corner0_Rounded: 'robot',
  EnvelopeNotification_Filled_Corner2_Rounded: 'envelope',
  Mark: 'graduation-cap',
  Newskie: 'newspaper',
  StarterPackMultiPathLarge: 'package',
  StarterPack_Stroke2_Corner0_Rounded: 'package',
  VerifiedCheck: 'seal-check',
  VerifierCheck: 'shield-check',
}

function writeIcon(file, name, weight) {
  const path = pathData(name, weight)
  const size = file.endsWith('_Large.svg') ? 64 : 24
  writeFileSync(join(app, file),
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ' + size + ' ' + size + '">' +
    '<path fill="currentColor" transform="scale(' + (size / 256) + ')" d="' + path + '"/></svg>\n')
}

for (const file of globSync('assets/icons/ui/*.svg', {cwd: app})) {
  const [name] = basename(file, '.svg').split('_')
  const canonical = name.replace(/([a-z0-9])([A-Z])/g, '$1-$2').toLowerCase()
  const weight = file.includes('Filled') ? 'fill' : file.includes('Stroke1') ? 'regular' : 'bold'
  writeIcon(file, aliases.get(name) ?? canonical, weight)
}
for (const file of globSync('assets/icons/brands/*.svg', {cwd: app})) {
  const name = basename(file, '.svg')
  const icon = brandIcons[name]
  if (!icon) throw new Error('Missing replacement for ' + name)
  writeIcon(file, icon, name.includes('Stroke') ? 'regular' : 'fill')
}
const shareSymbols = new Map([
  ['Discord', 'chat-circle-dots'], ['Facebook', 'users'], ['Germ', 'lock-key'],
  ['Line', 'chat-circle'], ['Messenger', 'chats'], ['Reddit', 'chats'],
  ['Signal', 'chat-circle'], ['Snapchat', 'camera'], ['Telegram', 'paper-plane-tilt'],
  ['Threads', 'at'], ['WhatsApp', 'phone'], ['X', 'share-network'],
])
for (const file of globSync('assets/icons/community/*.svg', {cwd: app})) {
  const name = basename(file, '.svg')
  writeIcon(file, shareSymbols.get(name) ?? 'link-simple', 'fill')
}

const rasterIcons = [...globSync('assets/app-icons/*.png', {cwd: app}), ...[
  'assets/favicon.png',
  'assets/logo.png',
  'assets/default-avatar.png',
  'assets/icon-android-foreground.png',
  'assets/icon-android-monochrome.png',
  'assets/icon-android-notification.png',
  'assets/splash/splash.png',
  'assets/splash/splash-dark.png',
  'assets/splash/android-splash-logo-white.png',
  'assets/kawaii.png',
  'assets/kawaii_smol.png',
  'assets/icons/community/germ_logo.webp',
]]

function writeRaster(file, image) {
  return image.toFormat(extname(file).slice(1)).toFile(join(app, file) + '.new')
}

async function replaceRasters(files, render) {
  for (const file of files) {
    const original = join(app, file)
    const {width, height} = await sharp(original).metadata()
    const image = await render(file, width, height)
    await writeRaster(file, image)
    renameSync(original + '.new', original)
  }
}

await replaceRasters(rasterIcons, async (file, width, height) => {
  const isLauncher = file.startsWith('assets/app-icons/')
  const plain = file.includes('flat_white')
  const dark = /dark|black|midnight/.test(file)
  const primary = '#204899'
  const background = isLauncher ? (plain ? '#ffffff' : dark ? '#162644' : primary) : undefined
  const ink = file.includes('monochrome') ? '#000000'
    : isLauncher && !plain || /notification|white|splash/.test(file)
      ? '#ffffff' : primary
  const name = file.includes('avatar') ? 'user-circle'
    : file.includes('kawaii') ? 'smiley' : file.includes('germ_logo') ? 'lock-key' : 'graduation-cap'
  const foreground = Buffer.from(sourceIcon(name, 'fill').replace('currentColor', ink))
  const fraction = file.includes('foreground') || file.includes('monochrome') ? 0.54
    : isLauncher ? 0.64 : 0.90
  const size = Math.max(1, Math.round(Math.min(width, height) * fraction))
  const art = await sharp(foreground).resize(size, size).png().toBuffer()
  return sharp({create: {width, height, channels: 4, background: background ?? '#00000000'}})
    .composite([{input: art, gravity: 'centre'}])
})

await replaceRasters([
  ...globSync('assets/illustrations/*.webp', {cwd: app}),
  ...globSync('assets/images/**/*.{webp,png,jpg}', {cwd: app}),
], async (file, originalWidth, originalHeight) => {
  const scale = Math.min(1, 1440 / Math.max(originalWidth, originalHeight))
  const width = Math.max(1, Math.round(originalWidth * scale))
  const height = Math.max(1, Math.round(originalHeight * scale))
  const splash = file.startsWith('assets/illustrations/')
  const dark = /dark|dim/.test(file)
  const darkBg = file.includes('dim') ? '#222b40' : '#181f32'
  const background = dark ? darkBg : '#edf2ff'
  let image = sharp({create: {width, height, channels: 4, background}})
  if (file.includes('chat-desktop-bg') || file.includes('chat-mobile-bg')) return image

  const name = splash ? 'reading' : /verification|selfie/.test(file) ? 'selfie'
    : /invite|friends|groupchats/.test(file) ? 'loving'
      : /welcome|bookmarks|value_prop_1/.test(file) ? 'reading'
        : /announcement|value_prop_2/.test(file) ? 'unboxing' : 'strolling'
  let illustration = readFileSync(join(gallery, 'doodles', name + '.svg'), 'utf8')
  if (dark) illustration = illustration.replaceAll('#000000', '#CEDBFA').replaceAll('#FFFFFF', '#536386')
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
  if (source === modified) throw new Error('No change made in ' + file)
  writeFileSync(path, modified)
}

const mark = pathData('graduation-cap')
for (const file of ['Logo.tsx', 'Logomark.tsx']) {
  update('src/view/icons/' + file, source => source
    .replace(/viewBox="0 0 \d+ \d+"/, 'viewBox="0 0 256 256"')
    .replace(/\bd="[^"]+"/, 'd="' + mark + '"')
    .replace('accessibilityLabel="Bluesky"', 'accessibilityLabel="Open Campus"'))
}
function replaceWordmark(file, badge, fontSize) {
  update(file, source => {
    let markShown = !badge
    return source
      .replace('import Svg, {Path', 'import Svg, {Text' + (badge ? ', Path' : ''))
      .replace(/<Path[\s\S]*?\/>/g, () => {
        if (markShown) return ''
        markShown = true
        return '<Path fill={' + badge.fill + '} d="' + mark + '" ' +
          'transform="' + badge.transform + '" />'
      })
      .replace('</Svg>', '<Text x="' + (badge?.textX ?? 0) +
        '" y="' + (badge?.textY ?? 12) + '" fontSize={' + fontSize + '} ' +
        'fontWeight="700" fill={' + (badge?.textFill ?? 'fill || pal.text.color') +
        '}>Open Campus</Text>\n    </Svg>')
  })
}
replaceWordmark('src/view/icons/Logotype.tsx', null, 9.7)
replaceWordmark('src/view/icons/LogomarkWithType.tsx', {
  fill: 'fill || t.atoms.text.color', transform: 'translate(0 1) scale(0.12)',
  textX: 34, textY: 22, textFill: 'fill || t.atoms.text.color',
}, 14)
replaceWordmark('src/components/icons/Logo.tsx', {
  fill: 'markFill ?? fill', transform: 'scale(0.48)',
  textX: 134, textY: 84, textFill: 'textFill ?? fill',
}, 56)

const sharePath = 'src/components/ShareDialog/icons.tsx'
const shareFiles = [
  ['MessagesBubble', 'chat-circle-text'],
  ['SnapchatGhost', 'camera'],
  ['GmailColor', 'envelope-simple'],
  ['MailEnvelope', 'envelope'],
]
writeFileSync(join(app, sharePath),
  "import {createSinglePathSVG} from '#/components/icons/TEMPLATE'\n\n" +
  shareFiles.map(([name, icon]) => 'export const ' + name + ' = createSinglePathSVG({\n' +
    "  path: '" + pathData(icon) + "',\n  viewBox: '0 0 256 256',\n})\n").join('\n'))

for (const file of ['src/view/shell/Drawer.tsx', 'src/view/shell/desktop/RightNav.tsx']) {
  update(file, source => source
    .replaceAll('/profile/sawaratsuki.bsky.social', 'https://phosphoricons.com/')
    .replaceAll('@sawaratsuki.bsky.social', 'Phosphor Icons'))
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
console.log('Prepared Android release artwork from Phosphor Icons and Open Doodles')
