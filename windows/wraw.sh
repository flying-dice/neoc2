# wraw.sh FILE [LINES]: compares line by line on Windows (Wine)
cd /tmp/lutewin/s; timeout 100 ../w.sh ../lute.exe $1 </dev/null >../ra.txt 2>&1; timeout 100 ../w.sh ../neoc.exe -A $1 </dev/null >../rb.txt 2>&1; N=${2:-40} python3 - <<'P'
import os
a=open('/tmp/lutewin/ra.txt',errors='replace').read().replace('\r','').split('\n');b=open('/tmp/lutewin/rb.txt',errors='replace').read().replace('\r','').split('\n')
print(len(a),len(b));n=0
for x,y in zip(a,b):
  if x!=y:
    n+=1
    if n<int(os.environ['N']):print('L  ',x[:200]);print('N  ',y[:200])
print(n)
P
