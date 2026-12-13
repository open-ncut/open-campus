import {bskyTitle} from '../headings'

let mockClosed: boolean
jest.mock('#/env', () => ({
  get OPEN_CAMPUS_CLOSED() {
    return mockClosed
  },
}))

it.each([
  {closed: true, brand: 'Open Campus'},
  {closed: false, brand: 'Bluesky'},
])('uses $brand in page titles', ({closed, brand}) => {
  mockClosed = closed
  expect(bskyTitle('Discover', '3')).toBe(`(3) Discover — ${brand}`)
})
