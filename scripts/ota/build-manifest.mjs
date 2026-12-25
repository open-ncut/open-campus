#!/usr/bin/env node
import crypto from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'

function usage() {
  console.error(`Usage: build-manifest.mjs [options]
  --export-dir <dir>       Path to expo export output containing metadata.json
  --out-dir <dir>          Output directory (writes assets/ and release/)
  --public-url <url>       Public origin, e.g. https://open.oak.md
  --runtime-version <ver>  Runtime version, e.g. oc-1
  --channel <name>         OTA channel (default: production)
  --platform <name>        Platform: android | ios (default: android)
  --private-key <path>     Path to RSA private key PEM
  --cert <path>            Optional public X.509 cert PEM to self-verify signature
  --commit <sha>           Optional git commit SHA recorded in metadata
  --app-version <ver>      Optional app version recorded in extra.expoClient
  --app-name <name>        Optional app name recorded in extra.expoClient
  --app-slug <slug>        Optional app slug recorded in extra.expoClient
`)
  process.exit(2)
}

function parseArgs(argv) {
  const opts = {
    channel: 'production',
    platform: 'android',
    appName: 'Open Campus',
    appSlug: 'open-campus',
  }
  for (let i = 0; i < argv.length; i++) {
    const flag = argv[i]
    const next = argv[i + 1]
    switch (flag) {
      case '--export-dir':
        opts.exportDir = next
        i++
        break
      case '--out-dir':
        opts.outDir = next
        i++
        break
      case '--public-url':
        opts.publicUrl = next
        i++
        break
      case '--runtime-version':
        opts.runtimeVersion = next
        i++
        break
      case '--channel':
        opts.channel = next
        i++
        break
      case '--platform':
        opts.platform = next
        i++
        break
      case '--private-key':
        opts.privateKey = next
        i++
        break
      case '--cert':
        opts.cert = next
        i++
        break
      case '--commit':
        opts.commit = next
        i++
        break
      case '--app-version':
        opts.appVersion = next
        i++
        break
      case '--app-name':
        opts.appName = next
        i++
        break
      case '--app-slug':
        opts.appSlug = next
        i++
        break
      case '-h':
      case '--help':
        usage()
        break
      default:
        console.error(`Unknown option: ${flag}`)
        usage()
    }
  }
  for (const required of [
    'exportDir',
    'outDir',
    'publicUrl',
    'runtimeVersion',
    'privateKey',
  ]) {
    if (!opts[required]) {
      console.error(`Missing required option: --${required.replace(/[A-Z]/g, m => `-${m.toLowerCase()}`)}`)
      usage()
    }
  }
  return opts
}

function contentTypeForExt(ext) {
  switch (ext.toLowerCase().replace(/^\./, '')) {
    case 'hbc':
    case 'js':
    case 'bundle':
      return 'application/javascript'
    case 'json':
      return 'application/json'
    case 'png':
      return 'image/png'
    case 'jpg':
    case 'jpeg':
      return 'image/jpeg'
    case 'webp':
      return 'image/webp'
    case 'avif':
      return 'image/avif'
    case 'gif':
      return 'image/gif'
    case 'svg':
      return 'image/svg+xml'
    case 'ttf':
      return 'font/ttf'
    case 'otf':
      return 'font/otf'
    case 'woff':
      return 'font/woff'
    case 'woff2':
      return 'font/woff2'
    case 'mp3':
      return 'audio/mpeg'
    case 'wav':
      return 'audio/wav'
    case 'mp4':
      return 'video/mp4'
    default:
      return 'application/octet-stream'
  }
}

function hashFile(filePath) {
  const buf = fs.readFileSync(filePath)
  const sha256 = crypto.createHash('sha256').update(buf).digest()
  const md5 = crypto.createHash('md5').update(buf).digest('hex')
  return {
    sha256Base64Url: sha256.toString('base64url'),
    sha256Hex: sha256.toString('hex'),
    md5Hex: md5,
  }
}

function stageAsset(srcPath, ext, assetsOutDir, publicOrigin) {
  const cleanExt = ext.replace(/^\./, '').toLowerCase() || 'bin'
  const {sha256Base64Url, sha256Hex, md5Hex} = hashFile(srcPath)
  const fileName = `${sha256Hex}.${cleanExt}`
  const destPath = path.join(assetsOutDir, fileName)
  if (!fs.existsSync(destPath)) {
    fs.copyFileSync(srcPath, destPath)
  }
  return {
    hash: sha256Base64Url,
    key: md5Hex,
    fileExtension: `.${cleanExt}`,
    contentType: contentTypeForExt(cleanExt),
    url: `${publicOrigin}/updates/assets/${fileName}`,
  }
}

const opts = parseArgs(process.argv.slice(2))
const publicOrigin = opts.publicUrl.replace(/\/+$/, '')
const metadataPath = path.join(opts.exportDir, 'metadata.json')
if (!fs.existsSync(metadataPath)) {
  console.error(`error: metadata.json not found in ${opts.exportDir}`)
  process.exit(1)
}

const metadata = JSON.parse(fs.readFileSync(metadataPath, 'utf8'))
const platformMeta = metadata.fileMetadata?.[opts.platform]
if (!platformMeta?.bundle) {
  console.error(`error: metadata.json has no bundle entry for platform "${opts.platform}"`)
  process.exit(1)
}

const assetsOutDir = path.join(opts.outDir, 'assets')
const releaseOutDir = path.join(opts.outDir, 'release')
fs.mkdirSync(assetsOutDir, {recursive: true})
fs.mkdirSync(releaseOutDir, {recursive: true})

const bundleSrc = path.join(opts.exportDir, platformMeta.bundle)
const bundleExt = path.extname(platformMeta.bundle) || '.hbc'
const launchAsset = stageAsset(bundleSrc, bundleExt, assetsOutDir, publicOrigin)

const assets = (platformMeta.assets ?? []).map(asset => {
  const src = path.join(opts.exportDir, asset.path)
  return stageAsset(src, asset.ext || path.extname(asset.path), assetsOutDir, publicOrigin)
})

const updateId = crypto.randomUUID()
const manifest = {
  id: updateId,
  createdAt: new Date().toISOString(),
  runtimeVersion: opts.runtimeVersion,
  launchAsset,
  assets,
  metadata: {
    channel: opts.channel,
    ...(opts.commit ? {commit: opts.commit} : {}),
  },
  extra: {
    expoClient: {
      name: opts.appName,
      slug: opts.appSlug,
      ...(opts.appVersion ? {version: opts.appVersion} : {}),
      runtimeVersion: opts.runtimeVersion,
    },
  },
}

const manifestJson = JSON.stringify(manifest)
const manifestBytes = Buffer.from(manifestJson, 'utf8')

const privateKeyPem = fs.readFileSync(opts.privateKey, 'utf8')
const signatureBuf = crypto.sign('RSA-SHA256', manifestBytes, privateKeyPem)
const signatureHeader = `sig="${signatureBuf.toString('base64')}", keyid="main", alg="rsa-v1_5-sha256"`

if (opts.cert) {
  const certPem = fs.readFileSync(opts.cert, 'utf8')
  const verified = crypto.verify('RSA-SHA256', manifestBytes, certPem, signatureBuf)
  if (!verified) {
    console.error('error: generated RSA-SHA256 signature failed verification against certificate!')
    process.exit(1)
  }
}

fs.writeFileSync(path.join(releaseOutDir, 'manifest.json'), manifestBytes)
fs.writeFileSync(path.join(releaseOutDir, 'manifest.sig'), `${signatureHeader}\n`, 'utf8')
fs.writeFileSync(path.join(releaseOutDir, 'update-id.txt'), `${updateId}\n`, 'utf8')

console.log(
  JSON.stringify(
    {
      updateId,
      runtimeVersion: opts.runtimeVersion,
      channel: opts.channel,
      platform: opts.platform,
      assetsCount: assets.length,
      launchAssetUrl: launchAsset.url,
      verifiedWithCert: Boolean(opts.cert),
    },
    null,
    2,
  ),
)
