export function compareFilterEntries(left, right) {
  if (right.count !== left.count) {
    return right.count - left.count;
  }
  return left.label.localeCompare(right.label);
}
