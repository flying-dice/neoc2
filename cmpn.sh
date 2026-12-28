timeout 170 /tmp/lute1/x/lute $1 </dev/null >/tmp/cmp/a.txt 2>&1; echo "lute $?"
timeout 170 $2 -A $1 </dev/null >/tmp/cmp/b.txt 2>&1; echo "neoc $?"
sed -i 's,\./,,g; s/0x[0-9a-f]\{8,\}/PTR/g' a.txt b.txt; wc -l a.txt b.txt | head -2; diff a.txt b.txt > d.txt; grep -c '^<' d.txt
