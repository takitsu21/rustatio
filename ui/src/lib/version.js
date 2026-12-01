const sectionStart = /^\[workspace\.package\][ \t]*$/m;

// Read the version from the workspace package section only. Cargo requires a
// static manifest version, so the release workflow rewrites this value before
// building; the UI must display that same value.
export function parseCargoVersion(manifest) {
  const normalized = manifest.replace(/\r\n?/g, '\n');
  const start = sectionStart.exec(normalized);
  if (!start) {
    throw new Error('Cargo.toml is missing a [workspace.package] section');
  }

  const rest = normalized.slice(start.index + start[0].length);
  const nextSection = rest.search(/^\[/m);
  const section = nextSection === -1 ? rest : rest.slice(0, nextSection);

  const version = /^version[ \t]*=[ \t]*"([^"]+)"[ \t]*$/m.exec(section);
  if (!version) {
    throw new Error('Cargo.toml [workspace.package] is missing a version');
  }

  return version[1];
}
