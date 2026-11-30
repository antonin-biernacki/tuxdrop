# Builds and installs the translations. `meson compile -C <build>
# tuxdrop-pot` updates tuxdrop.pot from the sources in POTFILES, and
# `tuxdrop-update-po` the .po files from it.
i18n.gettext(
  meson.project_name(),
  args: [
    '--from-code=UTF-8',
    '--add-comments=TRANSLATORS:',
    '--package-name=' + meson.project_name(),
    '--msgid-bugs-address=https://github.com/antonin-biernacki/tuxdrop/issues',
    # Python and JavaScript use _(); n_() marks a Rust constant translated
    # where it shows.
    '--keyword=_',
    '--keyword=n_',
  ],
)

# Each translation: its format strings match the English ones.
msgfmt = find_program('msgfmt', required: false)
if msgfmt.found()
  foreach lang : fs.read('LINGUAS').split()
    test('po-' + lang, msgfmt, args: ['--check', '--output-file=/dev/null', files(lang + '.po')])
  endforeach
endif
