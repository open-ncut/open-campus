export const CUSTOM_FONT_FAMILY = 'OpenCampusCustomFont'
export const MAX_CUSTOM_FONT_BYTES = 30 * 1024 * 1024

export type CustomFontInfo = {
  name: string
  size: number
}

export type CustomFontFileInput = {
  name: string
  size: number
  data: ArrayBuffer
}

export function loadSavedCustomFont(): Promise<CustomFontInfo | null> {
  return Promise.resolve(null)
}

export function saveCustomFont(
  _file: CustomFontFileInput,
): Promise<CustomFontInfo> {
  return Promise.reject(new Error('Custom font is only supported on web'))
}

export function clearCustomFont(): Promise<void> {
  return Promise.resolve()
}
