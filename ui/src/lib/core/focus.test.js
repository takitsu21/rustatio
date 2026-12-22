import assert from 'node:assert/strict';
import test from 'node:test';
import { dropUncheckedRadios, fromNestedDialog, wrapFocus } from './focus.js';

test('Tab wraps from the last control to the first', () => {
  assert.equal(wrapFocus(2, 3, false), 0);
  assert.equal(wrapFocus(0, 1, false), 0);
});

test('Shift+Tab wraps from the first control or the dialog itself to the last', () => {
  assert.equal(wrapFocus(0, 3, true), 2);
  assert.equal(wrapFocus(-1, 3, true), 2);
});

test('the browser handles every other move', () => {
  assert.equal(wrapFocus(-1, 3, false), null);
  assert.equal(wrapFocus(1, 3, false), null);
  assert.equal(wrapFocus(1, 3, true), null);
  assert.equal(wrapFocus(-1, 0, false), null);
});

test('a radio group with a selection is a single tab stop', () => {
  const radio = (name, checked) => ({ type: 'radio', name, checked, form: null });
  const [first, second, third] = [radio('a', false), radio('a', true), radio('a', false)];
  const other = radio('b', false);
  const button = { type: 'button', name: '' };
  assert.deepEqual(dropUncheckedRadios([first, second, third, other, button]), [
    second,
    other,
    button,
  ]);
});

test('only events from a dialog inside the current one count as nested', () => {
  const dialog = {};
  const event = (closest, contains) => ({
    target: { closest: () => closest },
    currentTarget: { contains: () => contains },
  });
  assert.equal(fromNestedDialog(event(dialog, true)), true);
  assert.equal(fromNestedDialog(event(dialog, false)), false);
  assert.equal(fromNestedDialog(event(null, false)), false);
});
