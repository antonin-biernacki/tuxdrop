project(
  'tuxdrop',
  version: '0.6.0',
  license: 'MIT',
  meson_version: '>= 1.4',
)

fs = import('fs')

# Public identifiers, shared with common/build.rs.
ids = {}
foreach line : fs.read('identifiers.env').split('\n')
  line = line.strip()
  if line != '' and not line.startswith('#')
    pair = line.split('=')
    ids += {pair[0].strip(): pair[1].strip()}
  endif
endforeach

# Derived as in common/build.rs.
window_id = ids['APP_ID'] + '.Send'

cargo = find_program('cargo')
cargo_manifest = meson.project_source_root() / 'Cargo.toml'
cargo_target_dir = meson.project_build_root() / 'cargo-target'
cargo_profile = get_option('buildtype') == 'debug' ? 'debug' : 'release'

custom_target(
  'tuxdrop-daemon',
  output: 'tuxdrop-daemon',
  command: [
    files('build-aux/cargo-build.sh'),
    cargo,
    cargo_manifest,
    cargo_target_dir,
    cargo_profile,
    'tuxdrop-daemon',
    '@OUTPUT@',
    get_option('prefix') / get_option('localedir'),
  ],
  console: true,
  build_always_stale: true,
  build_by_default: true,
  install: true,
  install_dir: get_option('libexecdir'),
)

custom_target(
  'tuxdrop',
  output: 'tuxdrop',
  command: [
    files('build-aux/cargo-build.sh'),
    cargo,
    cargo_manifest,
    cargo_target_dir,
    cargo_profile,
    'tuxdrop',
    '@OUTPUT@',
    get_option('prefix') / get_option('localedir'),
  ],
  console: true,
  build_always_stale: true,
  build_by_default: true,
  install: true,
  install_dir: get_option('bindir'),
)

custom_target(
  'tuxdrop-window',
  output: 'tuxdrop-window',
  command: [
    files('build-aux/cargo-build.sh'),
    cargo,
    cargo_manifest,
    cargo_target_dir,
    cargo_profile,
    'tuxdrop-window',
    '@OUTPUT@',
    get_option('prefix') / get_option('localedir'),
  ],
  console: true,
  build_always_stale: true,
  build_by_default: true,
  install: true,
  install_dir: get_option('libexecdir'),
)

i18n = import('i18n')
subdir('po')
subdir('data')
subdir('shell-extension')
subdir('nautilus')

gnome = import('gnome')
gnome.post_install(glib_compile_schemas: true)
meson.add_install_script(
  'build-aux/update-icon-cache.sh',
  get_option('prefix') / get_option('datadir') / 'icons' / 'hicolor',
  skip_if_destdir: true,
)

test(
  'version',
  files('build-aux/check-version.sh'),
  args: [meson.project_version(), cargo_manifest, files('packaging/rpm/tuxdrop.spec'), files('packaging/arch/PKGBUILD'), files('README.md')],
)

test(
  'cargo-test',
  cargo,
  args: ['test', '--manifest-path', cargo_manifest, '--target-dir', cargo_target_dir],
  timeout: 600,
)
