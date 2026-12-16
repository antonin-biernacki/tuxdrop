data_conf = configuration_data()
data_conf.set('APP_ID', ids['APP_ID'])
data_conf.set('WINDOW', get_option('prefix') / get_option('libexecdir') / 'tuxdrop-window')
# Needed at run time only: the daemon reaches the buses through it.
dbus_proxy = find_program('xdg-dbus-proxy', required: false)
data_conf.set('DBUS_PROXY', dbus_proxy.found() ? dbus_proxy.full_path() : '/usr/bin/xdg-dbus-proxy')
data_conf.set('DAEMON', get_option('prefix') / get_option('libexecdir') / 'tuxdrop-daemon')
# The daemon's sandbox hides the home folder. Installed there, as in
# ~/.local, it still needs its program, the settings' schema and the
# translations.
home = run_command('sh', '-c', 'printf %s "$HOME"', check: false).stdout()
if home != '' and get_option('prefix').startswith(home + '/')
  data_conf.set('HOME_INSTALL', ' ' + ' '.join([
    get_option('prefix') / get_option('libexecdir'),
    get_option('prefix') / get_option('datadir') / 'glib-2.0' / 'schemas',
    get_option('prefix') / get_option('localedir'),
  ]))
else
  data_conf.set('HOME_INSTALL', '')
endif

# Packages put user units in /usr/lib/systemd/user. systemd doesn't look in
# <prefix>/lib/systemd/user for other prefixes, such as ~/.local, but does
# in <datadir>/systemd/user.
if get_option('prefix') == '/usr'
  systemd_user_unit_dir = '/usr/lib/systemd/user'
else
  systemd_user_unit_dir = get_option('prefix') / get_option('datadir') / 'systemd' / 'user'
endif

# Started on demand through D-Bus activation, so the unit has no [Install].
configure_file(
  input: 'tuxdrop-daemon.service.in',
  output: 'tuxdrop-daemon.service',
  configuration: data_conf,
  install_dir: systemd_user_unit_dir,
)

foreach unit : ['tuxdrop-dbus-proxy', 'tuxdrop-prepare']
  configure_file(
    input: unit + '.service.in',
    output: unit + '.service',
    configuration: data_conf,
    install_dir: systemd_user_unit_dir,
  )
endforeach

# The part of each unit's sandbox that needs a user namespace, apart, so
# that tuxdrop-generator can leave it out where the system refuses them.
foreach unit : ['tuxdrop-daemon', 'tuxdrop-dbus-proxy', 'tuxdrop-prepare']
  isolation = configure_file(
    input: unit + '.service.d' / 'isolation.conf.in',
    output: unit + '-isolation.conf',
    configuration: data_conf,
  )
  install_data(
    isolation,
    install_dir: systemd_user_unit_dir / unit + '.service.d',
    rename: 'isolation.conf',
  )
endforeach

# systemd looks for user generators in /usr/lib and /usr/local/lib only,
# never in the home folder: installed there, TuxDrop always has the full
# sandbox (see docs/development.md).
if get_option('prefix') in ['/usr', '/usr/local']
  install_data(
    'tuxdrop-generator',
    install_dir: get_option('prefix') / 'lib' / 'systemd' / 'user-generators',
    install_mode: 'rwxr-xr-x',
  )
endif

test('generator', files('../build-aux/test-generator.sh'), args: [files('tuxdrop-generator')])
test(
  'units',
  files('../build-aux/test-units.sh'),
  args: files('tuxdrop-daemon.service.in', 'tuxdrop-dbus-proxy.service.in', 'tuxdrop-prepare.service.in'),
)

schema = configure_file(
  input: 'gschema.xml.in',
  output: ids['APP_ID'] + '.gschema.xml',
  configuration: {
    'APP_ID': ids['APP_ID'],
    'SCHEMA_PATH': '/' + ids['APP_ID'].replace('.', '/') + '/',
    'DOWNLOAD_DIR': ids['DOWNLOAD_DIR'],
    'GETTEXT_DOMAIN': meson.project_name(),
  },
  install_dir: get_option('datadir') / 'glib-2.0' / 'schemas',
)

glib_compile_schemas = find_program('glib-compile-schemas', required: false)
if glib_compile_schemas.found()
  test('gschema', glib_compile_schemas, args: ['--strict', '--dry-run', meson.current_build_dir()])
endif

configure_file(
  input: 'dbus.service.in',
  output: ids['APP_ID'] + '.service',
  configuration: data_conf,
  install_dir: get_option('datadir') / 'dbus-1' / 'services',
)

# The logo, in the icon theme under the application id, where GNOME finds
# it for the send window and its .desktop file.
icon_dir = get_option('datadir') / 'icons' / 'hicolor'
install_data('icons/tuxdrop.svg', install_dir: icon_dir / 'scalable' / 'apps', rename: ids['APP_ID'] + '.svg')
install_data(
  'icons/tuxdrop-symbolic.svg', 'icons/tuxdrop-disabled-symbolic.svg',
  'icons/tuxdrop-device-symbolic.svg', 'icons/tuxdrop-link-symbolic.svg',
  install_dir: icon_dir / 'symbolic' / 'apps',
  rename: [
    ids['APP_ID'] + '-symbolic.svg',
    ids['APP_ID'] + '-disabled-symbolic.svg',
    ids['APP_ID'] + '-device-symbolic.svg',
    ids['APP_ID'] + '-link-symbolic.svg',
  ],
)
# ~/TuxDrop's icon in Files, set by `tuxdrop-daemon --prepare`.
install_data('icons/tuxdrop-folder.svg', install_dir: icon_dir / 'scalable' / 'places', rename: ids['APP_ID'] + '-folder.svg')

# The receiver picker. Its name has to be its application id for GNOME to
# match its window. Hidden from the app grid: it is opened with files.
desktop_in = configure_file(
  input: 'window.desktop.in',
  output: window_id + '.desktop.in',
  configuration: data_conf,
)
desktop_file = i18n.merge_file(
  input: desktop_in,
  output: window_id + '.desktop',
  type: 'desktop',
  po_dir: meson.project_source_root() / 'po',
  install: true,
  install_dir: get_option('datadir') / 'applications',
)

# Turns the extension on at the first login after installing, once per
# user (daemon/src/extension.rs). Read from <sysconfdir>/xdg/autostart: for
# the /usr prefix of the packages, /etc/xdg/autostart.
autostart_file = configure_file(
  input: 'enable-extension.desktop.in',
  output: ids['APP_ID'] + '.Enable.desktop',
  configuration: data_conf,
  install_dir: get_option('sysconfdir') / 'xdg' / 'autostart',
)

desktop_file_validate = find_program('desktop-file-validate', required: false)
if desktop_file_validate.found()
  test('desktop-file', desktop_file_validate, args: [desktop_file])
  test('autostart-file', desktop_file_validate, args: [autostart_file])
endif
