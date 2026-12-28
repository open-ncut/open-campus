// Use the actual submitter, including keyboard submission of an appeal.
document.addEventListener('submit', event => {
  const message = event.submitter?.dataset.confirm
  if (message && !window.confirm(message)) {
    event.preventDefault()
    event.stopImmediatePropagation()
  }
}, true)

// Only swap validation fragments rendered by the admin templates. Axum may
// also return plain text or JSON errors, which must never be parsed as HTML.
const requestError = document.getElementById('request-error')

document.addEventListener('htmx:beforeRequest', () => {
  requestError.hidden = true
})

document.addEventListener('htmx:beforeSwap', event => {
  const {xhr} = event.detail
  if (xhr.status === 400 && xhr.getResponseHeader('Content-Type')?.startsWith('text/html')) {
    event.detail.shouldSwap = true
    event.detail.isError = false
  } else if (xhr.status >= 400 && !xhr.getResponseHeader('HX-Redirect')) {
    showRequestError()
  }
})

function showRequestError() {
  requestError.hidden = false
  requestError.scrollIntoView({block: 'nearest'})
}

document.addEventListener('htmx:sendError', showRequestError)
document.addEventListener('htmx:timeout', showRequestError)
document.addEventListener('htmx:afterRequest', event => {
  const {elt, xhr} = event.detail
  if (elt.id !== 'notice-form') return
  // A correction or retry must not carry over a previous broadcast choice.
  elt.elements.confirm_all.checked = false
  if (xhr.status === 200) elt.reset()
})

// Without JavaScript all navigation links stay visible on narrow screens.
const menu = document.getElementById('menu-button')
const sidebar = document.getElementById('sidebar')
const compact = window.matchMedia('(max-width: 1150px)')

function setMenu(open) {
  menu.setAttribute('aria-expanded', String(open))
  sidebar.hidden = compact.matches && !open
}

menu.hidden = false
setMenu(false)
compact.addEventListener('change', () => setMenu(false))
menu.addEventListener('click', () => {
  setMenu(sidebar.hidden)
  if (!sidebar.hidden) sidebar.querySelector('[aria-current]')?.focus()
})
document.addEventListener('keydown', event => {
  if (event.key === 'Escape' && compact.matches && !sidebar.hidden) {
    setMenu(false)
    menu.focus()
  }
})

// Retain the original server timestamp in markup and on hover. Leave unknown
// values as supplied, including dates without an explicit UTC offset.
function formatTimes(root) {
  for (const time of root.querySelectorAll('time[datetime]')) {
    const raw = time.dateTime
    const date = new Date(raw)
    if (!/(Z|[+-]\d\d:\d\d)$/.test(raw) || !Number.isFinite(date.getTime())) continue
    time.title = raw
    const utc = date.toISOString().slice(0, 19).replace('T', ' ')
    time.textContent = utc + ' UTC'
  }
}

formatTimes(document)
document.addEventListener('htmx:load', event => formatTimes(event.detail.elt))
