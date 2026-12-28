import re,sys,types
sys.path.insert(0,"/tmp/f/net")
out="/home/user/net/crates/neoc-cli/tests/lute-1.0.0/"
def esc(b):
    o="";i=0
    while i<len(b):
        n=1
        while i+n<len(b) and b[i+n]==b[i]: n+=1
        c=b[i]; s={13:"\\r",10:"\\n",9:"\\t",92:"\\\\"}.get(c) or (chr(c) if 32<=c<127 and chr(c) not in "{|" else f"\\x{c:02x}")
        if n>20: o+=f"{{{n}:{s}}}"; i+=n
        else: o+=s; i+=1
    return o
def part(p):
    if isinstance(p,float): return "<wait>"
    if isinstance(p,str): return f"<{p}>"
    return esc(p)
# the server
s=open("/tmp/f/net/probe2.py").read(); a=s.index("G=lambda"); b=s.index("from concurrent")
import socket,struct,time,hashlib,base64,gzip,zlib,os
class T: port=1
ns=dict(re=re,open=lambda p:open("/tmp/f/net/"+p)); exec(s[a:b],ns)
C,P=ns["C"],ns["P"]
skip={"get /headernumber","slow yield then close"}
with open(out+"net-server-requests.txt","w") as f:
    for k,v in {**{k:[v] for k,v in C.items()},**P,"half closed":[C["get /string"],"end"]}.items():
        if k not in skip: f.write(f"{k} => {' | '.join(map(part,v))}\n")
# sockets of the server
s=open("/tmp/f/net/wsprobe.py").read(); a=s.index("def F("); b=s.index("def one(k)")
ns=dict(re=re,struct=struct,open=lambda p:open("/tmp/f/net/"+p)); exec(s[a:b],ns)
skip={"upgrade /twice","upgrade /noargs"}
with open(out+"net-server-sockets-requests.txt","w") as f:
    for k,v in ns["J"].items():
        if k not in skip: f.write(f"{k} => {' | '.join('<end>' if p=='shut' else part(p) for p in v)}\n")
print(len(ns["J"]))
# the client
s=open("/tmp/f/net/raw.py").read(); b=s.index("def serve(c)")
ns=dict(sys=types.SimpleNamespace(argv=["",  "11111"])); exec(s[:b].replace("int(sys.argv[1])","11111"),ns)
ends=("/untilclose","/short","/chunkcut","/nothing","/garbage","/http09","/http10","/lengthword","/lengthminus","/lengthhuge","/lengthtwo","/http2","/http12","/http3","/headercut","/teencoding","/tegzip","/nostatus")
with open(out+"net-client-answers.txt","w") as f:
    for k,v in ns["A"].items():
        f.write(f"{k} => {part(v).replace('11111','PORT')}{' | <end>' if k in ends else ''}\n")
    f.write("/reset => <reset>\n/echo => <echo>\n/a%20b => <echo>\n")
s=open("/tmp/f/net/wsraw.py").read(); b=s.index("def frames(")
ns=dict(); exec(s[:b].replace("import socket","import socket").replace("open(sys.argv[2],\"w\",buffering=1)","None").replace("int(sys.argv[1])","1"),ns)
A="s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
up=f"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {A}\r\n\r\n".encode()
with open(out+"net-client-sockets-answers.txt","w") as f:
    for k,v in ns["S"].items():
        if k in("/with","/echo"): continue
        f.write(f"{k} => {' | '.join(map(part,[up,*v,*(['end'] if k.startswith('/drop') else [])]))}\n")
    f.write(f"/quiet => {part(up)}\n")
    for k,v in ns["H"].items():
        f.write(f"{k} => {' | '.join(map(part,[v.replace('@',A).encode(),*([ns['F'](1,b'on'),ns['C']()] if '101' in v else [])]))}\n")
