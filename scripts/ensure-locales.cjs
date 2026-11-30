// web-env.sh runs this from social-app with its local tools on PATH.
const {execFileSync} = require('node:child_process')
const {statSync} = require('node:fs')
const config = require('../social-app/lingui.config.ts').default

const configTime = Math.max(
  statSync('lingui.config.ts').mtimeMs,
  statSync('pnpm-lock.yaml').mtimeMs,
)
for (const locale of config.locales) {
  const catalog = `src/locale/locales/${locale}/messages`
  const sourceTime = statSync(`${catalog}.po`).mtimeMs
  const output = statSync(`${catalog}.ts`, {throwIfNoEntry: false})
  if (!output || output.mtimeMs < Math.max(sourceTime, configTime)) {
    execFileSync('lingui', ['compile'], {stdio: 'inherit'})
    break
  }
}
