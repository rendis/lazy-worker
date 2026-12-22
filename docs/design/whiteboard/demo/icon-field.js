import { createElement } from 'lucide'
import './icon-field.css'

// The leading icon and input share a focus border. An optional submit button stays independently focusable.
export function iconField(type, label, icon, submit) {
  const field = document.createElement(submit ? 'form' : 'div')
  field.className = 'wb-icon-field'
  const leading = createElement(icon)
  leading.setAttribute('aria-hidden', 'true')
  const input = document.createElement('input')
  input.type = type
  input.placeholder = label
  input.setAttribute('aria-label', label)
  input.autocomplete = 'off'
  field.append(leading, input)
  if (submit) {
    submit.type = 'submit'
    field.append(submit)
  }
  return { field, input }
}
