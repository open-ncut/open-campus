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
const fontsRoot = path.join(distDir, 'assets', 'assets', 'fonts')
const interRegularDir = fs.existsSync(path.join(fontsRoot, 'inter-web'))
  ? 'inter-web'
  : 'inter'
function findFontHash(dirName, prefix) {
  const dir = path.join(fontsRoot, dirName)
  if (!fs.existsSync(dir)) return null
  const found = fs
    .readdirSync(dir)
    .find(name => name.startsWith(prefix) && name.endsWith('.woff2'))
  return found || null
}
const interRegular = findFontHash(interRegularDir, 'InterVariable.')
const interItalic = findFontHash('inter', 'InterVariable-Italic.')
if (!interRegular || !interItalic) {
  throw new Error(
    `Could not find Inter font files in ${fontsRoot}. ` +
      'Update post-web-build.js if the font emit path changed.',
  )
}

const interFontPath = '/assets/assets/fonts/'
const interRegularUrl = `${interFontPath}${interRegularDir}/`
const interItalicUrl = `${interFontPath}inter/`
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
    `/assets/assets/fonts/${interRegularDir}/InterVariable.woff2`,
    `${interRegularUrl}${interRegular}`,
  )
  .replaceAll(
    '/assets/assets/fonts/inter/InterVariable-Italic.woff2',
    `${interItalicUrl}${interItalic}`,
  )
  .replace('src="/theme-init.js"', `src="${hashedThemeInitUrl}"`)
  .replace(
    /<script\b([^>]*\bsrc="[^"]*\/_expo\/static\/js\/[^"]+"[^>]*)>/g,
    (full, attrs) =>
      /\bfetchpriority=/.test(attrs)
        ? full
        : `<script${attrs} fetchpriority="high">`,
  )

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

/*
 * Granular chunking emits many small shared chunks. The initial authenticated
 * Home route needs ~80 of them, which is an HTTP waterfall on mobile. Coalesce
 * the chunks owned by the Home route (the web Home facade and its lazy Home
 * component) into a single content-hashed file and rewrite path references.
 * Other routes keep their async chunks and only fetch this bundle if they need
 * one of its modules.
 */
function coalesceHomeRouteChunks() {
  const webDir = path.join(distDir, '_expo/static/js/web')
  if (!fs.existsSync(webDir)) return

  function parsePathsBlocks(source) {
    const blocks = []
    let cursor = 0
    while ((cursor = source.indexOf('"paths":{', cursor)) !== -1) {
      const start = source.indexOf('{', cursor)
      let depth = 0
      let end = start
      for (let i = start; i < source.length; i++) {
        if (source[i] === '{') depth++
        else if (source[i] === '}') {
          depth--
          if (depth === 0) {
            end = i
            break
          }
        }
      }
      try {
        const parsed = JSON.parse(source.slice(start, end + 1))
        for (const [key, urls] of Object.entries(parsed)) {
          blocks.push({
            key,
            files: urls.map(url => path.basename(String(url))),
          })
        }
      } catch {
        // Ignore anything that is not a serialized paths table.
      }
      cursor = end + 1
    }
    return blocks
  }

  function dedupePathTables(source) {
    let cursor = 0
    let search = 0
    let out = ''
    while (true) {
      const marker = source.indexOf('"paths":{', search)
      if (marker === -1) break
      const start = source.indexOf('{', marker)
      let depth = 0
      let end = start
      let inString = false
      let escaped = false
      for (let i = start; i < source.length; i++) {
        const ch = source[i]
        if (inString) {
          if (escaped) escaped = false
          else if (ch === '\\') escaped = true
          else if (ch === '"') inString = false
          continue
        }
        if (ch === '"') {
          inString = true
          continue
        }
        if (ch === '{') depth++
        else if (ch === '}') {
          depth--
          if (depth === 0) {
            end = i
            break
          }
        }
      }
      let deduped = null
      try {
        const parsed = JSON.parse(source.slice(start, end + 1))
        if (
          parsed &&
          typeof parsed === 'object' &&
          !Array.isArray(parsed) &&
          Object.values(parsed).every(
            urls =>
              Array.isArray(urls) &&
              urls.every(url => typeof url === 'string'),
          )
        ) {
          const chunkPrefix = '/static/_expo/static/js/web/'
          deduped = Object.fromEntries(
            Object.entries(parsed).map(([key, urls]) => [
              key,
              [...new Set(urls)].map(url =>
                url.startsWith(chunkPrefix)
                  ? url.slice(chunkPrefix.length)
                  : url,
              ),
            ]),
          )
        }
      } catch {
        // Not a serialized paths table; leave the source untouched.
      }
      if (deduped) {
        out += source.slice(cursor, start) + JSON.stringify(deduped)
        cursor = end + 1
        search = cursor
      } else {
        search = marker + 1
      }
    }
    out += source.slice(cursor)
    return out
  }

  const entryName = jsEntries
    .map(url => path.basename(url))
    .find(name => name.startsWith('index-'))
  if (!entryName) return
  const entryPath = path.join(webDir, entryName)
  if (!fs.existsSync(entryPath)) return
  const entrySource = fs.readFileSync(entryPath, 'utf8')
  const mainBlocks = parsePathsBlocks(entrySource)

  const isHomeFacade = file => {
    const full = path.join(webDir, file)
    if (!fs.existsSync(full)) return false
    const text = fs.readFileSync(full, 'utf8')
    return (
      text.includes('isFollowingV2HomeForkEnabled') &&
      /\.HomeScreen=function/.test(text)
    )
  }

  const wrapperBlock = mainBlocks.find(block =>
    block.files.some(file => isHomeFacade(file)),
  )
  if (!wrapperBlock) return

  const files = new Set()
  for (const file of wrapperBlock.files) files.add(file)

  // The web facade lazily imports the Following v2 Home implementation, but
  // that branch is behind a runtime feature flag and is not loaded on startup
  // in closed builds. Keep it as its own async chunk instead of pulling its
  // entire dependency closure into the initial Home bundle.

  // Small startup-only lazy modules mounted by the authenticated shell (the
  // Nux dialogs and invite entry) are also fetched on the first Home render.
  // Include them in the same bundle instead of paying extra request waves.
  const startupMarkers = ['groupchats_announcement']
  for (const block of mainBlocks) {
    const first = block.files[0]
    if (!first) continue
    const full = path.join(webDir, first)
    if (!fs.existsSync(full)) continue
    const text = fs.readFileSync(full, 'utf8')
    if (
      startupMarkers.some(marker => text.includes(marker)) &&
      block.files.length <= 16
    ) {
      for (const name of block.files) files.add(name)
    }
  }

  const existing = [...files].filter(file =>
    fs.existsSync(path.join(webDir, file)),
  )
  if (existing.length < 2) return

  const mergedBase = {name: ''}
  const transformed = new Map()
  for (const file of existing) {
    const full = path.join(webDir, file)
    const text = fs
      .readFileSync(full, 'utf8')
      .replace(/\/\/# sourceMappingURL=.*$/gm, '')
    transformed.set(file, text)
  }
  const original = existing
    .map(file => transformed.get(file))
    .join('\n')
  const hash = crypto
    .createHash('sha256')
    .update(original)
    .digest('hex')
    .slice(0, 16)
  const mergedName = `__shared-home.${hash}.js`
  mergedBase.name = mergedName

  const replacements = existing.map(file => ({
    file,
    re: new RegExp(file.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'g'),
  }))

  function rewrite(text) {
    let out = text
    for (const {re} of replacements) out = out.replace(re, mergedName)
    return out
  }

  // Rewrite path tables in every emitted JS file, including modules contained
  // in the merged bundle, before deleting the source files.
  const allJs = fs
    .readdirSync(webDir)
    .filter(name => name.endsWith('.js'))
    .filter(name => !existing.includes(name) && name !== mergedName)
  const rewritten = new Map()
  for (const name of allJs) {
    const full = path.join(webDir, name)
    const before = fs.readFileSync(full, 'utf8')
    const after = dedupePathTables(rewrite(before))
    if (after !== before) rewritten.set(full, after)
  }

  const merged = dedupePathTables(rewrite(original))
  for (const file of existing) {
    const p = path.join(webDir, file)
    fs.rmSync(p, {force: true})
    fs.rmSync(`${p}.map`, {force: true})
  }
  for (const [full, content] of rewritten) {
    fs.writeFileSync(full, content)
  }
  fs.writeFileSync(path.join(webDir, mergedName), merged)
  console.log(
    `Coalesced ${existing.length} Home route chunks into ${mergedName} (${(
      Buffer.byteLength(merged) / 1024
    ).toFixed(0)} KiB)`,
  )
  return mergedName
}

if (!process.env.OC_SKIP_COALESCE) {
  const homeBundleName = coalesceHomeRouteChunks()
  if (homeBundleName) {
    const htmlPath = path.join(distDir, 'index.html')
    let html = fs.readFileSync(htmlPath, 'utf8')
    const preloads = [homeBundleName]

    const tags = preloads
      .filter(name => !html.includes(name))
      .map(
        name =>
          `<link rel="preload" as="script" href="/static/_expo/static/js/web/${name}" fetchpriority="low">`,
      )
      .join('\n')
    if (tags) {
      html = html.replace('</head>', `${tags}\n</head>`)
      fs.writeFileSync(htmlPath, html)
    }
  }
}
