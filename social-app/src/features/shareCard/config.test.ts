import {resolveShareCardEnabled} from './config'

describe('resolveShareCardEnabled', () => {
  it('defaults web on', () => {
    expect(resolveShareCardEnabled({isWeb: true, flag: undefined})).toBe(true)
  })

  it('defaults native off', () => {
    expect(resolveShareCardEnabled({isWeb: false, flag: undefined})).toBe(false)
  })

  it('honors explicit true and false', () => {
    expect(resolveShareCardEnabled({isWeb: false, flag: 'true'})).toBe(true)
    expect(resolveShareCardEnabled({isWeb: true, flag: 'false'})).toBe(false)
  })
})
