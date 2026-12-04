#!/bin/sh
# Checks that no unit asks, outside its isolation.conf, for what needs a
# user namespace: tuxdrop-generator only replaces that drop-in, so such an
# option elsewhere keeps the services from starting where the system
# refuses user namespaces (226/NAMESPACE, as on Ubuntu).
# Usage: test-units.sh <unit>...
set -eu

pattern='^(Private[A-Za-z]*|Protect[A-Za-z]*|ProcSubset|BindPaths|BindReadOnlyPaths|TemporaryFileSystem|NoExecPaths|ExecPaths|ReadOnlyPaths|ReadWritePaths|InaccessiblePaths|RootDirectory|RootImage|MountAPIVFS)='
status=0
for unit in "$@"; do
    if grep -nE "$pattern" "$unit"; then
        echo "test-units.sh: $unit: move the lines above to its isolation.conf" >&2
        status=1
    fi
done
exit $status
