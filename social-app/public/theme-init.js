try {
  const theme = localStorage.getItem('ALF_THEME')
  if (theme === 'light' || theme === 'dark' || theme === 'dim') {
    document.documentElement.classList.add(`theme--${theme}`)
  } else if (
    theme === 'system-dark' &&
    window.matchMedia('(prefers-color-scheme: dark)').matches
  ) {
    document.documentElement.classList.add('theme--dark')
  }
  const accent = localStorage.getItem('ALF_ACCENT_COLOR')
  if (accent && /^#[0-9a-fA-F]{6}$/.test(accent)) {
    document.documentElement.style.setProperty('--accent', accent)
  }
} catch {}
