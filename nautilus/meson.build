nautilus_conf = configuration_data()
nautilus_conf.set('WINDOW', get_option('prefix') / get_option('libexecdir') / 'owlypost-window')

# Installed even without nautilus-python, which only loads it at run time.
nautilus_extension = configure_file(
  input: 'owlypost.py.in',
  output: 'owlypost.py',
  configuration: nautilus_conf,
  install_dir: get_option('datadir') / 'nautilus-python' / 'extensions',
)

python = find_program('python3', required: false)
if python.found()
  test('nautilus-extension', python, args: ['-m', 'py_compile', nautilus_extension])
endif
