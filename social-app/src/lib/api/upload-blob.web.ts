import {type BlobRef, type Client, type EncodingString} from '@atproto/lex'

/**
 * The blob-upload response body: `{blob}`. lex `Client.uploadBlob` returns the
 * full XRPC response, so this helper unwraps `res.body` for callers.
 */
type UploadBlobResult = {blob: BlobRef}

/**
 * Web implementation of {@link uploadBlob}. It avoids importing
 * `expo-file-system` for the native `file://` copy/rename workaround.
 *
 * @param encoding Allows overriding the blob's type. Passed as the lex upload
 * option (NEVER a content-type header - lex-client throws if the encoding is
 * set via headers).
 */
export async function uploadBlob(
  client: Client,
  input: string | Blob,
  encoding?: string,
): Promise<UploadBlobResult> {
  if (input instanceof Blob) {
    return uploadBlobResult(client, input, encoding)
  }

  if (typeof input === 'string') {
    if (input.startsWith('data:') || input.startsWith('blob:')) {
      const blob = await fetch(input).then(r => r.blob())
      return uploadBlobResult(client, blob, encoding)
    }
    if (input.startsWith('file:') || input.startsWith('/')) {
      const uri = input.startsWith('/') ? `file://${input}` : input
      const blob = await new Promise<Blob>((resolve, reject) => {
        const xhr = new XMLHttpRequest()
        xhr.onload = () => resolve(xhr.response)
        xhr.onerror = () => reject(new Error('Failed to load blob'))
        xhr.responseType = 'blob'
        xhr.open('GET', uri, true)
        xhr.send(null)
      })
      return uploadBlobResult(client, blob, encoding)
    }
  }

  throw new TypeError(`Invalid uploadBlob input: ${typeof input}`)
}

async function uploadBlobResult(
  client: Client,
  blob: Blob,
  encoding?: string,
): Promise<UploadBlobResult> {
  const res = await client.uploadBlob(blob, {
    encoding: encoding as EncodingString | undefined,
    maxRetries: 2,
  })
  return {blob: res.body.blob}
}
