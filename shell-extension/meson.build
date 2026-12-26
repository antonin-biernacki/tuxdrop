extension_dir = get_option('datadir') / 'gnome-shell' / 'extensions' / ids['EXTENSION_UUID']

extension_conf = configuration_data()
extension_conf.set('APP_ID', ids['APP_ID'])
extension_conf.set('EXTENSION_UUID', ids['EXTENSION_UUID'])
extension_conf.set('VERSION', meson.project_version())
extension_conf.set('DOWNLOAD_DIR', ids['DOWNLOAD_DIR'])
extension_conf.set('GETTEXT_DOMAIN', meson.project_name())
extension_conf.set('DAEMON', get_option('prefix') / get_option('libexecdir') / 'tuxdrop-daemon')

foreach name : ['metadata.json', 'config.js']
  configure_file(
    input: name + '.in',
    output: name,
    configuration: extension_conf,
    install_dir: extension_dir,
  )
endforeach

install_data(
  'compat.js', 'daemon.js', 'extension.js', 'icons.js', 'logo.js', 'notifications.js', 'prefs.js',
  'requestDialog.js', 'shortcuts.js', 'visibility.js', 'wifiDialog.js',
  install_dir: extension_dir,
)

# The logo, also in the icon theme (data/meson.build): the extension keeps
# its own copy, to show it when installed on its own.
install_data(
  '../data/icons/tuxdrop.svg', '../data/icons/tuxdrop-symbolic.svg',
  '../data/icons/tuxdrop-disabled-symbolic.svg', '../data/icons/tuxdrop-ten-minutes-symbolic.svg',
  '../data/icons/tuxdrop-until-off-symbolic.svg', '../data/icons/tuxdrop-dot-symbolic.svg',
  '../data/icons/tuxdrop-near-arcs-symbolic.svg', '../data/icons/tuxdrop-far-arcs-symbolic.svg',
  install_dir: extension_dir / 'icons',
)

# GNOME Shell looks for the translations of an extension in its locale/
# folder, else in its own prefix. Installed elsewhere, as in ~/.local, the
# folder links to ours.
if get_option('prefix') != '/usr'
  install_symlink(
    'locale',
    pointing_to: get_option('prefix') / get_option('localedir'),
    install_dir: extension_dir,
  )
endif
