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
