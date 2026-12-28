# run.sh NEOC MODULE : compares one module
n=$(echo $2 | tr '/@' '__'); a=out/$n.l; b=out/$n.n
timeout 100 /tmp/lute1/x/lute every.luau $2 </dev/null >$a 2>&1; ra=$?
timeout 100 $1 -A every.luau $2 </dev/null >$b 2>&1; rb=$?
sed -E -i "s/0x[0-9a-f]{6,}/PTR/g" $a $b
echo "$2 lute=$ra neoc=$rb lines=$(wc -l <$a)/$(wc -l <$b) differ=$(diff $a $b | grep -c '^<') $(tail -1 $a | cut -c1-60)"
