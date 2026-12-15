/* oxlint-disable import/no-nodejs-modules -- Test compares inlined CSS against installed package file. */
import fs from 'node:fs'

import {REACT_CROP_CSS} from './reactCropCss'

describe('reactCropCss', () => {
  it('stays in sync with react-image-crop/dist/ReactCrop.css', () => {
    const installedCss = fs.readFileSync(
      require.resolve('react-image-crop/dist/ReactCrop.css'),
      'utf8',
    )
    expect(REACT_CROP_CSS.trim()).toBe(installedCss.trim())
  })
})
