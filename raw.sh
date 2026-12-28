cd /tmp/cmp; timeout 100 /tmp/lute1/x/lute $1 > ra.txt 2>&1; timeout 100 $2 -A $1 > rb.txt 2>&1; python3 - <<'P'
a=open('/tmp/cmp/ra.txt',errors='replace').read().split('\n');b=open('/tmp/cmp/rb.txt',errors='replace').read().split('\n')
print(len(a),len(b));n=0
for x,y in zip(a,b):
  if x!=y:
    n+=1
    if n<60:print('L',x[:170]);print('N  ',y.split('\t',1)[-1][:170])
print(n)
P
