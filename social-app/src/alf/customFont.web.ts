import {createStore, del, get, set} from 'idb-keyval'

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

const CUSTOM_FONT_KEY = 'custom'
const store = createStore('open-campus-fonts', 'fonts')

let activeFace: FontFace | null = null
let generation = 0

function assertFontFaceSupport() {
  if (
    typeof FontFace === 'undefined' ||
    typeof document === 'undefined' ||
    !('fonts' in document)
  ) {
    throw new Error('FontFace API is not supported in this environment')
  }
}

async function loadFace(data: ArrayBuffer): Promise<FontFace> {
  assertFontFaceSupport()
  const face = new FontFace(CUSTOM_FONT_FAMILY, data.slice(0))
  await face.load()
  return face
}

function activateFace(face: FontFace) {
  if (activeFace) {
    document.fonts.delete(activeFace)
  }
  document.fonts.add(face)
  activeFace = face
}

export async function loadSavedCustomFont(): Promise<CustomFontInfo | null> {
  const op = ++generation
  try {
    const record = await get<CustomFontFileInput>(CUSTOM_FONT_KEY, store)
    if (
      op !== generation ||
      !record ||
      !(record.data instanceof ArrayBuffer) ||
      record.data.byteLength === 0 ||
      record.data.byteLength > MAX_CUSTOM_FONT_BYTES
    ) {
      return null
    }
    const face = await loadFace(record.data)
    if (op !== generation) {
      return null
    }
    activateFace(face)
    return {name: record.name, size: record.size}
  } catch {
    return null
  }
}

export async function saveCustomFont(
  file: CustomFontFileInput,
): Promise<CustomFontInfo> {
  if (
    file.data.byteLength === 0 ||
    file.data.byteLength > MAX_CUSTOM_FONT_BYTES
  ) {
    throw new Error('Invalid font file size')
  }
  const op = ++generation
  const face = await loadFace(file.data)
  if (op !== generation) {
    return {name: file.name, size: file.size}
  }
  await set(CUSTOM_FONT_KEY, file, store)
  if (op !== generation) {
    return {name: file.name, size: file.size}
  }
  activateFace(face)
  return {name: file.name, size: file.size}
}

export async function clearCustomFont(): Promise<void> {
  ++generation
  if (activeFace && typeof document !== 'undefined' && 'fonts' in document) {
    document.fonts.delete(activeFace)
  }
  activeFace = null
  await del(CUSTOM_FONT_KEY, store)
}
