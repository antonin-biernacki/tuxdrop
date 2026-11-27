extension_dir = get_option('datadir') / 'gnome-shell' / 'extensions' / ids['EXTENSION_UUID']

extension_conf = configuration_data()
extension_conf.set('APP_ID', ids['APP_ID'])
extension_conf.set('EXTENSION_UUID', ids['EXTENSION_UUID'])
extension_conf.set('VERSION', meson.project_version())

foreach name : ['metadata.json', 'config.js']
  configure_file(
    input: name + '.in',
    output: name,
    configuration: extension_conf,
    install_dir: extension_dir,
  )
endforeach

install_data('extension.js', install_dir: extension_dir)
