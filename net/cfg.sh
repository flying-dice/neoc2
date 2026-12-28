cd /tmp/f/net; one(){ o=$(timeout 8 $1 cfg.luau $2 2>&1 </dev/null); c=$?; [ $c = 0 ] || o="$o [status $c]"; echo "$2 $o"; }; export -f one
seq 0 55 | xargs -P 8 -I{} bash -c "one $1 {}" | sort -n
