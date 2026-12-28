# bash cmp.sh FILE.luau NEOC : what differs between Lute 1.0.0 (<) and neoc (>)
timeout 60 /tmp/lute1/x/lute $1 </dev/null >/tmp/cmp/a.txt 2>&1; echo "lute $?"
timeout 60 $2 -A $1 </dev/null >/tmp/cmp/b.txt 2>&1; echo "neoc $?"
sed -i "s,\./,,g" /tmp/cmp/a.txt
wc -l /tmp/cmp/a.txt /tmp/cmp/b.txt | head -2; diff /tmp/cmp/a.txt /tmp/cmp/b.txt >/tmp/cmp/d.txt; grep -c '^<' /tmp/cmp/d.txt
