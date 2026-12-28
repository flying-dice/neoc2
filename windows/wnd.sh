cd /tmp/lutewin/s; timeout 110 ../w.sh ../lute.exe $1 >../ra.txt 2>&1 </dev/null; timeout 110 ../w.sh ../neoc.exe -A $1 >../rb.txt 2>&1 </dev/null
n() { tr -d '\r' <$1 | sed -E 's/ERR [0-9]+ /ERR /; s#^\./[a-z0-9]+\.luau:[0-9]+: ##; s#^@?[a-z/]+[0-9]*\.luau:[0-9]+: ##; s/lute\.exe/PROG/g; s/neoc\.exe/PROG/g'; }
diff -a <(n ../ra.txt) <(n ../rb.txt)
