import {describe, expect, it, jest} from '@jest/globals'

import {type CampusXrpcClient, CampusXrpcError} from '#/lib/campus-xrpc'
import {TRANSLATE_TEXT_PATH, translateText} from '#/lib/translation/api'

jest.mock('#/state/session/network', () => ({
  networkAwareFetch: jest.fn(),
}))

jest.mock('#/state/session', () => ({
  useMaybePdsClient: jest.fn(),
}))

function makeResponse(status: number, body: unknown): Response {
  return {
    ok: status >= 200 && status < 300,
    status,
    text: jest
      .fn<() => Promise<string>>()
      .mockResolvedValue(body !== undefined ? JSON.stringify(body) : ''),
  } as unknown as Response
}

function makeMockClient(
  fetchHandler: jest.MockedFunction<
    NonNullable<CampusXrpcClient>['agent']['fetchHandler']
  >,
): NonNullable<CampusXrpcClient> {
  return {
    agent: {
      did: 'did:plc:alice',
      fetchHandler,
    },
  }
}

describe('translation api', () => {
  it('posts text and targetLanguage without sourceLanguage when omitted', async () => {
    const fetchHandler = jest.fn<
      NonNullable<CampusXrpcClient>['agent']['fetchHandler']
    >(() =>
      Promise.resolve(
        makeResponse(200, {
          translatedText: '你好',
          targetLanguage: 'zh-CN',
          sourceLanguage: 'en',
        }),
      ),
    )

    const result = await translateText(makeMockClient(fetchHandler), {
      text: 'Hello',
      targetLanguage: 'zh-CN',
    })

    expect(result).toEqual({
      translatedText: '你好',
      targetLanguage: 'zh-CN',
      sourceLanguage: 'en',
    })
    expect(fetchHandler).toHaveBeenCalledWith(TRANSLATE_TEXT_PATH, {
      method: 'POST',
      headers: {'Content-Type': 'application/json'},
      body: JSON.stringify({text: 'Hello', targetLanguage: 'zh-CN'}),
      signal: undefined,
    })
  })

  it('includes sourceLanguage and signal when provided', async () => {
    const controller = new AbortController()
    const fetchHandler = jest.fn<
      NonNullable<CampusXrpcClient>['agent']['fetchHandler']
    >(() =>
      Promise.resolve(
        makeResponse(200, {
          translatedText: 'Hello',
          targetLanguage: 'en',
          sourceLanguage: 'zh',
        }),
      ),
    )

    await translateText(
      makeMockClient(fetchHandler),
      {
        text: '你好',
        targetLanguage: 'en',
        sourceLanguage: 'zh',
      },
      {signal: controller.signal},
    )

    expect(fetchHandler).toHaveBeenCalledWith(TRANSLATE_TEXT_PATH, {
      method: 'POST',
      headers: {'Content-Type': 'application/json'},
      body: JSON.stringify({
        text: '你好',
        targetLanguage: 'en',
        sourceLanguage: 'zh',
      }),
      signal: controller.signal,
    })
  })

  it('rejects unauthenticated calls when client is null', async () => {
    await expect(
      translateText(null, {text: 'Hello', targetLanguage: 'zh-CN'}),
    ).rejects.toMatchObject({
      name: 'CampusXrpcError',
      code: 'AuthenticationRequired',
      status: 401,
    })
  })

  it('propagates server 503 ServiceUnavailable as CampusXrpcError', async () => {
    const fetchHandler = jest.fn<
      NonNullable<CampusXrpcClient>['agent']['fetchHandler']
    >(() =>
      Promise.resolve(
        makeResponse(503, {
          error: 'ServiceUnavailable',
          message: 'Translation service is not configured',
        }),
      ),
    )

    await expect(
      translateText(makeMockClient(fetchHandler), {
        text: 'Hello',
        targetLanguage: 'zh-CN',
      }),
    ).rejects.toEqual(
      expect.objectContaining({
        constructor: CampusXrpcError,
        code: 'ServiceUnavailable',
        status: 503,
      }),
    )
  })
})
