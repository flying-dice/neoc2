import socket,struct,subprocess,sys,time,os,re,threading
from concurrent.futures import ThreadPoolExecutor
import itertools
cmd=sys.argv[1:]; ports=itertools.count(int(os.environ.get("BASE","18601"))); D="/dev/shm/wsp"; os.makedirs(D,exist_ok=True)
def F(op,b=b"",fin=1,mask=1,rsv=0):
    n=len(b); h=bytes([fin<<7|rsv<<4|op]); m=128 if mask else 0
    h+=bytes([m|n]) if n<126 else bytes([m|126])+struct.pack(">H",n) if n<65536 else bytes([m|127])+struct.pack(">Q",n)
    return h+(b"\0\0\0\0" if mask else b"")+b
K="Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"; W="Upgrade: websocket\r\nConnection: Upgrade\r\n"+K+"Sec-WebSocket-Version: 13\r\n"
G=lambda p="/yes",h=W,m="GET":f"{m} {p} HTTP/1.1\r\nHost: a\r\n{h}\r\n".encode()
C=lambda c=1000,r=b"":F(8,struct.pack(">H",c)+r)
def parse(b):
    o=[]
    while len(b)>=2:
        n=b[1]&127; i=2
        if n==126: n=struct.unpack(">H",b[2:4])[0]; i=4
        elif n==127: n=struct.unpack(">Q",b[2:10])[0]; i=10
        p=b[i:i+n]; o.append(f"{b[0]:02x} {b[1]>>7} {len(p)}{'' if len(p)==n else '/'+str(n)} {p[:24]!r}"); b=b[i+n:]
    if b: o.append("rest %r"%b)
    return o
J={}
for p in "/yes /after /twice /no /refuse /text /error /errorafter /errortable /yield /yieldafter /upgradelater /noargs /dot /anytable /options /spawn".split(): J["upgrade "+p]=[G(p),F(1,b"hi"),C()]
J.update({"plain request":[G("/yes","")],"plain body":[G("/yes","Content-Length: 2\r\n","POST")+b"ab"],"no key":[G("/yes","Upgrade: websocket\r\nConnection: Upgrade\r\n")],"no upgrade header":[G("/yes",K)],"other upgrade":[G("/yes","Upgrade: h2c\r\nConnection: Upgrade\r\n"+K),F(1,b"hi")],"upper upgrade":[G("/yes",W.replace("websocket","WebSocket")),F(1,b"hi")],"no connection header":[G("/yes","Upgrade: websocket\r\n"+K),F(1,b"hi")],"short key":[G("/yes",W.replace("dGhlIHNhbXBsZSBub25jZQ==","abc")),F(1,b"hi")],"version 8":[G("/yes",W.replace("13","8")),F(1,b"hi")],"no version":[G("/yes",W.replace("Sec-WebSocket-Version: 13\r\n","")),F(1,b"hi")],"post":[G("/yes",W,"POST"),F(1,b"hi")],
"protocol":[G("/yes",W+"Sec-WebSocket-Protocol: a, b\r\n"),F(1,b"hi")],"extensions":[G("/yes",W+"Sec-WebSocket-Extensions: permessage-deflate; client_max_window_bits\r\n"),F(1,b"hi")],"query":[G("/yes?a=1"),C()],"with handshake":[G()+F(1,b"early")+C()]})
M={"text":[F(1,b"hi")],"binary":[F(2,b"a\0b")],"empty":[F(1),F(2)],"bad utf8":[F(1,b"\xff")],"split utf8":[F(1,b"\xc3",0),F(0,b"\xa4")],"fragments":[F(1,b"ab",0),F(0,b"cd",0),F(0,b"ef")],"fragments with ping":[F(1,b"ab",0),F(9,b"p"),F(0,b"cd")],"continuation alone":[F(0,b"x")],"text in fragments":[F(1,b"ab",0),F(1,b"cd")],"ping":[F(9,b"pp")],"ping 0":[F(9)],"ping 126":[F(9,b"p"*126)],"pong":[F(10,b"p")],"ping fragment":[F(9,b"p",0)],"rsv":[F(1,b"x",rsv=4)],"op 3":[F(3,b"x")],"op 11":[F(11,b"x")],"unmasked":[F(1,b"hi",mask=0)],
"close":[C()],"close empty":[F(8)],"close 1":[F(8,b"\3")],"close bye":[C(1001,b"bye")],"close 4000":[C(4000,b"x")],"close 1005":[C(1005)],"close 1006":[C(1006)],"close 999":[C(999)],"close 5000":[C(5000)],"close bad utf8":[C(1000,b"\xff")],"close long":[C(1000,b"r"*123)],"close too long":[C(1000,b"r"*124)],"message after close":[C()+F(1,b"late")],"drop":["shut"],"reset":["reset"],"70000":[F(1,b"a"*70000)],"16 MiB":[F(1,b"a"*(16<<20))],"16 MiB and 1":[F(1,b"a"*((16<<20)+1))],"8 and 9 MiB":[F(1,b"a"*(8<<20),0),F(0,b"a"*(9<<20))],"split":[F(1,b"hello")[:4],F(1,b"hello")[4:]]}
for k,v in M.items(): J["frame "+k]=[G(),*v]
for t in ["send","large","bare","error","wait","same","close","close nil","close word","close text","close table","close fraction","close long","close big","close minus","close 0","close 999","close 1000","close 1001","close 1002","close 1003","close 1004","close 1005","close 1006","close 1007","close 1011","close 1012","close 1014","close 1015","close 1016","close 2999","close 3000","close 4000","close 4999","close 5000"]: J["say "+t]=[G(),F(1,t.encode())]
def one(k):
    port=next(ports); log=f"{D}/{port}"; open(log,"w").close(); err=open(log+".err","w")
    p=subprocess.Popen(cmd+["wsserver.luau",str(port),log],stdout=subprocess.DEVNULL,stderr=err,stdin=subprocess.DEVNULL)
    for _ in range(100):
        try: s=socket.create_connection(("127.0.0.1",port)); break
        except OSError: time.sleep(.05)
    b=b""; end="open"; s.settimeout(.3)
    def read(t):
        nonlocal b,end
        s.settimeout(t)
        try:
            while True:
                d=s.recv(1<<20)
                if not d: end="closed"; return
                b+=d
        except socket.timeout: pass
        except OSError as e: end=type(e).__name__
    head=None
    for st in J[k]:
        try:
            if st=="shut": s.shutdown(socket.SHUT_WR)
            elif st=="reset": s.setsockopt(socket.SOL_SOCKET,socket.SO_LINGER,struct.pack("ii",1,0)); s.close(); end="reset"; break
            else: s.settimeout(3); s.sendall(st)
        except OSError as e: end="send "+type(e).__name__
        if s.fileno()>=0: read(.08)
    if s.fileno()>=0: read(.3); s.close()
    time.sleep(.15); code=p.poll()
    if code is None: p.kill()
    p.wait(); h,_,rest=b.partition(b"\r\n\r\n"); h=re.sub(rb"[Dd]ate: [^\r]*",b"Date: X",h)
    o=[f"## {k} => {end}{'' if code is None else ' server ended '+str(code)}",f"  head {h!r}"]
    o+=["  frame "+x for x in parse(rest)] if h.startswith(b"HTTP/1.1 101") else [f"  body {rest[:300]!r}"]
    o+=["  | "+l for l in open(log).read().split("\n") if l]
    e=open(log+".err").read().strip()
    if e: o.append("  stderr "+repr(e[-300:]))
    return re.sub(r"[^ \"']*wsserver.luau",'wsserver.luau',"\n".join(o)).replace(str(port),"PORT")
with ThreadPoolExecutor(8) as e: print("\n".join(e.map(one,J)))
