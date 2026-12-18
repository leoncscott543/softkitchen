#!/bin/bash
# Finder opens .command files in Terminal. Keep the caller's working directory.
exec /bin/bash "$(dirname "$0")/halo" "$@"
