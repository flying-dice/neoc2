m=${1%.*}; f=out/o_$(echo $1 | tr '/@' '__')
timeout 9 /tmp/lute1/x/lute small.luau $m $1 </dev/null 2>&1 | sed -E 's/0x[0-9a-f]{6,}/PTR/g' >$f.l; 
timeout 9 /tmp/neoc-all -A small.luau $m $1 </dev/null 2>&1 | sed -E 's/0x[0-9a-f]{6,}/PTR/g' >$f.n
echo "$1 $(wc -l <$f.l) $(wc -l <$f.n) differ=$(diff $f.l $f.n | grep -c '^[<>]')"
