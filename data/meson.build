data_conf = configuration_data()
data_conf.set('APP_ID', ids['APP_ID'])
data_conf.set('DOWNLOAD_DIR', ids['DOWNLOAD_DIR'])
data_conf.set('DAEMON', get_option('prefix') / get_option('libexecdir') / 'owlypost-daemon')

# Started on demand through D-Bus activation, so the unit has no [Install].
configure_file(
  input: 'owlypost-daemon.service.in',
  output: 'owlypost-daemon.service',
  configuration: data_conf,
  install_dir: get_option('prefix') / 'lib' / 'systemd' / 'user',
)

configure_file(
  input: 'dbus.service.in',
  output: ids['APP_ID'] + '.service',
  configuration: data_conf,
  install_dir: get_option('datadir') / 'dbus-1' / 'services',
)
