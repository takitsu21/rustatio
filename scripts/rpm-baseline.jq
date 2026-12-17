def version:
  if test("^v[0-9]+\\.[0-9]+\\.[0-9]+$")
  then ltrimstr("v") | split(".") | map(tonumber)
  else empty end;

($tag | version) as $target
| [ .[][]
    | select(.draft or .prerelease | not)
    | .tag_name
    | select(version < $target) ]
| max_by(version) // error("No stable release before \($tag)")
