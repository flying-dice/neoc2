#!/bin/bash
# w.sh PROGRAM ARGS... : a Windows program in Wine, with a clean environment
exec env -i HOME=/root PATH=/usr/bin:/bin WINEDEBUG=-all WINEPREFIX=/tmp/wp ${EXTRA_ENV} wine "$@"
