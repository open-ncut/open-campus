const theme = localStorage.getItem('ALF_THEME')
if (theme) {
  document.documentElement.classList.add(`theme--${theme}`)
}
