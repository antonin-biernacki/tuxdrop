data_conf = configuration_data()
data_conf.set('APP_ID', ids['APP_ID'])
data_conf.set('DOWNLOAD_DIR', ids['DOWNLOAD_DIR'])
data_conf.set('WINDOW', get_option('prefix') / get_option('libexecdir') / 'owlypost-window')
data_conf.set('DAEMON', get_option('prefix') / get_option('libexecdir') / 'owlypost-daemon')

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
  input: 'owlypost-daemon.service.in',
  output: 'owlypost-daemon.service',
  configuration: data_conf,
  install_dir: systemd_user_unit_dir,
)

configure_file(
  input: 'dbus.service.in',
  output: ids['APP_ID'] + '.service',
  configuration: data_conf,
  install_dir: get_option('datadir') / 'dbus-1' / 'services',
)

# The receiver picker. Its name has to be its application id for GNOME to
# match its window. Hidden from the app grid: it is opened with files.
desktop_file = configure_file(
  input: 'window.desktop.in',
  output: window_id + '.desktop',
  configuration: data_conf,
  install_dir: get_option('datadir') / 'applications',
)

desktop_file_validate = find_program('desktop-file-validate', required: false)
if desktop_file_validate.found()
  test('desktop-file', desktop_file_validate, args: [desktop_file])
endif
