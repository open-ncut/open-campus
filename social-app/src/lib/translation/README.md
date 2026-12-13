# Translation

A hook for translating text via the Open Campus backend (`app.openncut.translate.text`) for inline display across Web, iOS, and Android.

## Translating text

```tsx
const langPrefs = useLanguagePrefs()
const {translate} = useTranslate({key: post.uri})

// ...

void translate({
  text: record.text,
  expectedTargetLanguage: langPrefs.primaryLanguage,
})
```

## Clearing/hiding a translation

```tsx
const {clearTranslation} = useTranslate({key: post.uri})

// ...

clearTranslation()
```

## Rendering a translation

```tsx
const {translationState} = useTranslate({key: post.uri})

// ...

switch (translationState.status) {
  case 'idle':
    // Default state; render a link or menu item that calls `translate`.
    break;
  case 'loading':
    // Backend translation is in progress; render a loading indicator.
    break;
  case 'success':
    // Translation complete; render `translationState.translatedText` and a control
    // that calls `clearTranslation`.
    break;
  case 'error':
    // Backend translation failed; render `translationState.message` and a
    // retry action calling `translate`.
    break;
}
```
