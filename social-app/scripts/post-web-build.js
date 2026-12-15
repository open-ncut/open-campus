/* oxlint-disable import/no-nodejs-modules, typescript/no-unsafe-call, typescript/no-unsafe-member-access -- Node build script operates on untyped build output. */
const path = require('node:path')
const fs = require('node:fs')
const crypto = require('node:crypto')

const projectRoot = path.join(__dirname, '..')
const distDir = path.join(projectRoot, 'dist')

const indexHtml = fs.readFileSync(path.join(distDir, 'index.html'), 'utf8')

// Verify Metro emitted JS entrypoints in dist/index.html.
const jsEntries = []
const jsRegex = /<script\b[^>]*src="[^"]*?(\/_expo\/static\/js\/[^"]+)"[^>]*>/g
let match
while ((match = jsRegex.exec(indexHtml)) !== null) {
  jsEntries.push(match[1])
}

if (jsEntries.length === 0) {
  throw new Error(
    'No JS entrypoints found in dist/index.html. ' +
      'Metro may have changed its output format; update post-web-build.js.',
  )
}

console.log(`Found ${jsEntries.length} script entrypoints`)

// Rewrite unhashed Inter font references in dist/index.html to Metro's
// content-hashed paths so @font-face resolves cleanly.
const fontsDir = path.join(distDir, 'assets', 'assets', 'fonts', 'inter')
function findFontHash(prefix) {
  if (!fs.existsSync(fontsDir)) return null
  const found = fs
    .readdirSync(fontsDir)
    .find(name => name.startsWith(prefix) && name.endsWith('.woff2'))
  return found || null
}
const interRegular = findFontHash('InterVariable.')
const interItalic = findFontHash('InterVariable-Italic.')
if (!interRegular || !interItalic) {
  throw new Error(
    `Could not find Inter font files in ${fontsDir}. ` +
      'Update post-web-build.js if the font emit path changed.',
  )
}

const interFontPath = '/assets/assets/fonts/inter/'
/*
 * Content-hash theme-init.js and serve it via /static/ so it gets `expires 1y`
 * without violating `script-src 'self'` (no inline scripts).
 */
function hashStaticScript(filename) {
  const srcPath = path.join(distDir, filename)
  if (!fs.existsSync(srcPath)) return `/${filename}`
  const buf = fs.readFileSync(srcPath)
  const hash = crypto
    .createHash('sha256')
    .update(buf)
    .digest('hex')
    .slice(0, 16)
  const base = filename.replace(/\.js$/, '')
  const hashedName = `${base}.${hash}.js`
  fs.writeFileSync(path.join(distDir, hashedName), buf)
  return `/static/${hashedName}`
}

const hashedThemeInitUrl = hashStaticScript('theme-init.js')

const fixedIndexHtml = indexHtml
  .replaceAll(
    '/assets/assets/fonts/inter/InterVariable.woff2',
    `${interFontPath}${interRegular}`,
  )
  .replaceAll(
    '/assets/assets/fonts/inter/InterVariable-Italic.woff2',
    `${interFontPath}${interItalic}`,
  )
  .replace('src="/theme-init.js"', `src="${hashedThemeInitUrl}"`)

/*
 * Development keeps loopback in the CSP so `expo start --web` can reach the
 * local Rust server. Production is served same-origin; strip those entries so a
 * static deployment does not inherit the wider development policy.
 */
const productionIndexHtml = fixedIndexHtml.replace(
  /(<meta\s+http-equiv="Content-Security-Policy"[\s\S]*?content=")([^"]*)(")/i,
  (_match, prefix, policy, suffix) => {
    const tightened = policy.replace(
      /\s+(?:https?|wss?):\/\/(?:localhost|127\.0\.0\.1):\*/g,
      '',
    )
    return `${prefix}${tightened}${suffix}`
  },
)

if (productionIndexHtml !== indexHtml) {
  console.log('Rewriting font paths and production CSP in dist/index.html')
  fs.writeFileSync(path.join(distDir, 'index.html'), productionIndexHtml)
}
