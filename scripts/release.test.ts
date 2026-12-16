// @vitest-environment node
import { changelogSection, checkRelease, commonVersion, readVersion } from './release.mjs';

const CHANGELOG = `# Changelog

## [Unreleased]

- Next thing

## [0.2.0] - 2027-01-10

### Added

- Feature B

## [0.1.0] - 2026-12-20

- Feature A

[0.2.0]: https://example.org/compare/v0.1.0...v0.2.0
`;

describe('release', () => {
  it('reads versions from JSON and from the [package] table of Cargo.toml', () => {
    expect(readVersion('package.json', '{"name":"weile","version":"0.1.0"}')).toBe('0.1.0');
    const cargo = '[package]\nname = "weile-app"\nversion = "0.1.0"\n\n[dependencies]\nserde = { version = "1" }\n';
    expect(readVersion('src-tauri/Cargo.toml', cargo)).toBe('0.1.0');
    expect(readVersion('x/Cargo.toml', '[dependencies]\nversion = "9"\n')).toBeNull();
  });

  it('requires one common version', () => {
    expect(commonVersion({ a: '0.1.0', b: '0.1.0' })).toBe('0.1.0');
    expect(() => commonVersion({ a: '0.1.0', b: '0.2.0' })).toThrow(/b: 0.2.0/);
    expect(() => commonVersion({ a: null })).toThrow();
  });

  it('extracts a version section up to the next heading or link list', () => {
    expect(changelogSection(CHANGELOG, '0.2.0')).toEqual({ date: '2027-01-10', body: '### Added\n\n- Feature B' });
    expect(changelogSection(CHANGELOG, '0.1.0')).toEqual({ date: '2026-12-20', body: '- Feature A' });
    expect(changelogSection(CHANGELOG, 'Unreleased')).toEqual({ date: null, body: '- Next thing' });
    expect(changelogSection(CHANGELOG, '0.3.0')).toBeNull();
  });

  it('checks tag, version and a dated, non-empty changelog section', () => {
    expect(checkRelease('v0.2.0', '0.2.0', CHANGELOG)).toBe('0.2.0');
    expect(() => checkRelease('v0.2.1', '0.2.0', CHANGELOG)).toThrow(/passt nicht/);
    expect(() => checkRelease('v0.3.0', '0.3.0', CHANGELOG)).toThrow(/keinen Abschnitt/);
    expect(() => checkRelease('v0.4.0', '0.4.0', '## [0.4.0]\n\n- x\n')).toThrow(/kein Datum/);
    expect(() => checkRelease('v0.5.0', '0.5.0', '## [0.5.0] - 2027-02-01\n\n## [0.4.0]\n')).toThrow(/leer/);
  });
});
