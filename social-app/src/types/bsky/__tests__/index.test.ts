import * as appBskyFeedDefs from '#/lexicons/app/bsky/feed/defs'
import * as appBskyFeedPost from '#/lexicons/app/bsky/feed/post'
import * as bsky from '#/types/bsky'

const now = () => new Date().toISOString()

/**
 * A structurally valid `app.bsky.feed.post` record.
 */
const validPost = {
  $type: 'app.bsky.feed.post',
  text: 'hello world',
  createdAt: now(),
}

/**
 * Right `$type`, but the body is invalid (`text` is not a string, `createdAt`
 * is not a datetime). Passes a `$type`-only guard, fails full validation.
 */
const invalidPost = {
  $type: 'app.bsky.feed.post',
  text: 123,
  createdAt: 'not-a-datetime',
}

/**
 * A different record type entirely - should fail even the fast guard.
 */
const wrongType = {
  $type: 'app.bsky.feed.like',
  subject: {uri: 'at://x', cid: 'y'},
  createdAt: now(),
}

describe('types/bsky lexicon schema helpers (#/lexicons)', () => {
  describe('isType (fast, $type-only)', () => {
    it('accepts a valid record', () => {
      expect(bsky.isType(appBskyFeedPost, validPost)).toBe(true)
    })

    it('rejects a $type mismatch', () => {
      expect(bsky.isType(appBskyFeedPost, wrongType)).toBe(false)
    })

    it('accepts an invalid body that has the right $type (dangerous semantics)', () => {
      /*
       * Mirrors `dangerousIsType`: only the `$type` is checked, so a
       * structurally invalid record still passes.
       */
      expect(bsky.isType(appBskyFeedPost, invalidPost)).toBe(true)
    })

    it('rejects a record with no $type at all', () => {
      expect(
        bsky.isType(appBskyFeedPost, {text: 'hi', createdAt: now()}),
      ).toBe(false)
    })

    it('accepts a schema passed as its namespace module or its main schema', () => {
      expect(bsky.isType(appBskyFeedPost, validPost)).toBe(true)
      expect(bsky.isType(appBskyFeedPost.main, validPost)).toBe(true)
    })

    it('returns false (does not throw) for null, undefined and non-objects', () => {
      /*
       * Mirrors the `dangerousIsType`/`is$typed` behavior - call sites pass
       * e.g. `post.record` which may be undefined.
       */
      expect(bsky.isType(appBskyFeedPost, null)).toBe(false)
      expect(bsky.isType(appBskyFeedPost, undefined)).toBe(false)
      expect(bsky.isType(appBskyFeedPost, 'string')).toBe(false)
    })

    it('requires a present $type for typed-object def schemas', () => {
      /*
       * The generated TypedObjectSchema.isTypeOf treats a missing $type as a
       * match (maybe-typed semantics). Our helper must NOT: when
       * discriminating unions by $type, an object without $type would
       * otherwise satisfy every branch.
       */
      expect(bsky.isType(appBskyFeedDefs.postView, {foo: 1})).toBe(false)
      expect(bsky.isType(appBskyFeedDefs.postView, {})).toBe(false)
      expect(
        bsky.isType(appBskyFeedDefs.postView, {
          $type: 'app.bsky.feed.defs#postView',
        }),
      ).toBe(true)
    })

    it('rejects what the schema own isTypeOf would accept or throw on', () => {
      /*
       * Pins the upstream behavior that justifies the hand-rolled check in
       * `isType`. If either of these expectations starts failing, upstream has
       * changed and `isType` can consider delegating to `isTypeOf`.
       */
      expect(appBskyFeedDefs.postView.isTypeOf({})).toBe(true)
      expect(() =>
        appBskyFeedPost.main.isTypeOf(
          null as unknown as {$type?: 'app.bsky.feed.post'},
        ),
      ).toThrow()
    })
  })

  describe('matches (full validation guard)', () => {
    it('accepts a valid record', () => {
      expect(bsky.matches(appBskyFeedPost, validPost)).toBe(true)
    })

    it('accepts a schema passed as its namespace module or its main schema', () => {
      expect(bsky.matches(appBskyFeedPost, validPost)).toBe(true)
      expect(bsky.matches(appBskyFeedPost.main, validPost)).toBe(true)
    })

    it('rejects a $type mismatch', () => {
      expect(bsky.matches(appBskyFeedPost, wrongType)).toBe(false)
    })

    it('rejects an invalid body even though the $type matches', () => {
      expect(bsky.matches(appBskyFeedPost, invalidPost)).toBe(false)
    })

    it('rejects null and undefined', () => {
      expect(bsky.matches(appBskyFeedPost, null)).toBe(false)
      expect(bsky.matches(appBskyFeedPost, undefined)).toBe(false)
    })
  })

  describe('safeParse (full validation, no throw)', () => {
    it('succeeds and returns the value for a valid record', () => {
      const result = bsky.safeParse(appBskyFeedPost, validPost)
      expect(result.success).toBe(true)
      if (result.success) {
        expect(result.value.text).toBe('hello world')
      }
    })

    it('fails with a reason for an invalid record', () => {
      const result = bsky.safeParse(appBskyFeedPost, invalidPost)
      expect(result.success).toBe(false)
      if (!result.success) {
        expect(result.reason).toBeDefined()
      }
    })

    it('accepts a schema passed as its main schema', () => {
      const result = bsky.safeParse(appBskyFeedPost.main, validPost)
      expect(result.success).toBe(true)
    })
  })

  describe('parse (full validation, throws)', () => {
    it('returns the typed value for a valid record', () => {
      const record = bsky.parse(appBskyFeedPost, validPost)
      expect(record.text).toBe('hello world')
    })

    it('throws for an invalid record', () => {
      expect(() => bsky.parse(appBskyFeedPost, invalidPost)).toThrow()
    })

    it('accepts a schema passed as its main schema', () => {
      expect(bsky.parse(appBskyFeedPost.main, validPost).text).toBe(
        'hello world',
      )
    })
  })
})
