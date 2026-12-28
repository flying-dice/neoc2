# f.sh FILE N : how often "end" gets lost, and how often the exit status is not 0
cd /tmp/lutewin/s; n=0; b=0; for i in $(seq $2); do timeout 60 ../w.sh ../neoc.exe -A $1 </dev/null >/tmp/o 2>/tmp/oe || b=$((b+1)); grep -aq "^end" /tmp/o || n=$((n+1)); done; echo "$1 lost $n bad status $b"
