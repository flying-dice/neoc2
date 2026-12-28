# Raw WebSocket server; the path selects what it sends, everything it receives goes to the log given
import socket,threading,sys,time,hashlib,base64,struct,re
port=int(sys.argv[1]); log=open(sys.argv[2],"w",buffering=1); lock=threading.Lock()
def F(op,b=b"",fin=1,mask=0,rsv=0,ln=None):
    n=len(b) if ln is None else ln; h=bytes([fin<<7|rsv<<4|op]); m=128 if mask else 0
    h+=bytes([m|n]) if n<126 else bytes([m|126])+struct.pack(">H",n) if n<65536 else bytes([m|127])+struct.pack(">Q",n)
    return h+(b"\1\2\3\4"+bytes(x^(1+i%4) for i,x in enumerate(b)) if mask else b)
C=lambda c=1000,r=b"":F(8,struct.pack(">H",c)+r)
S={ # frames; float = wait
"/text":[F(1,b"hi"),C()],"/binary":[F(2,b"a\0b"),C()],"/empty":[F(1),F(2),C()],"/nul":[F(1,b"a\0b"),C()],"/bad8":[F(1,b"\xff\xfe"),C()],
"/frag":[F(1,b"ab",0),F(0,b"cd",0),F(0,b"ef"),C()],"/fragbin":[F(2,b"ab",0),F(0,b"cd"),C()],"/fragwait":[F(1,b"ab",0),.05,F(0,b"cd"),C()],"/fragping":[F(1,b"ab",0),F(9,b"p"),F(0,b"cd"),C()],"/fragempty":[F(1,b"",0),F(0,b""),C()],
"/fragtext":[F(1,b"ab",0),F(1,b"cd"),C()],"/fragmixed":[F(1,b"ab",0),F(2,b"cd"),C()],"/cont":[F(0,b"x"),C()],
"/two":[F(1,b"1"),F(1,b"2"),F(2,b"3"),C()],"/split":[F(1,b"hello")[:3],.05,F(1,b"hello")[3:],C()],"/l125":[F(1,b"a"*125),C()],"/l126":[F(1,b"a"*126),C()],"/l70000":[F(1,b"a"*70000),C()],"/l20000":[F(2,b"b"*20000),C()],
"/ping":[F(9,b"pp"),.05,C()],"/ping0":[F(9),.05,C()],"/ping125":[F(9,b"p"*125),.05,C()],"/ping126":[F(9,b"p"*126),.05,C()],"/pong":[F(10,b"q"),C()],
"/close":[F(8)],"/close1":[F(8,b"\3")],"/closebye":[C(1001,b"bye")],"/close3000":[C(3000,"ä".encode())],"/close1005":[C(1005)],"/close0":[C(0)],"/close65535":[C(65535)],"/closelong":[C(1000,b"r"*123)],"/closetoolong":[C(1000,b"r"*130)],
"/drop":[],"/dropafter":[F(1,b"x")],"/dropfrag":[F(1,b"ab",0)],"/dropmid":[F(1,b"abcdef")[:4]],"/reset":["reset"],
"/masked":[F(1,b"hi",mask=1),C()],"/rsv":[F(1,b"hi",rsv=4),C()],"/op3":[F(3,b"x"),C()],"/op11":[F(11,b"x"),C()],"/pingfrag":[F(9,b"x",0),C()],"/afterclose":[C(),F(1,b"x")],
"/echo":["echo"],"/with":["with",F(1,b"now"),C()],"/huge":[F(1,b"c"*3000000),C()],
}
H={"/h200":"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n","/h404":"HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n","/h401":"HTTP/1.1 401 No\r\nContent-Length: 0\r\n\r\n","/h302":"HTTP/1.1 302 F\r\nLocation: /text\r\nContent-Length: 0\r\n\r\n","/hnone":"","/hbad":"xx\r\n\r\n",
"/noaccept":"HTTP/1.1 101 S\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n","/badaccept":"HTTP/1.1 101 S\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: x\r\n\r\n","/noupgrade":"HTTP/1.1 101 S\r\nSec-WebSocket-Accept: @\r\n\r\n","/only101":"HTTP/1.1 101 S\r\n\r\n","/protocol":"HTTP/1.1 101 S\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: @\r\nSec-WebSocket-Protocol: zz\r\nSec-WebSocket-Extensions: permessage-deflate\r\n\r\n"}
def frames(c,path,first=b""):
    b=first; c.settimeout(.5)
    def need(n):
        nonlocal b
        while len(b)<n:
            d=c.recv(65536)
            if not d: raise EOFError
            b+=d
    try:
        while True:
            need(2); op=b[0]; n=b[1]&127; m=b[1]>>7; o=2
            if n==126: need(4); n=struct.unpack(">H",b[2:4])[0]; o=4
            elif n==127: need(10); n=struct.unpack(">Q",b[2:10])[0]; o=10
            need(o+4*m+n); k=b[o:o+4]; p=b[o+4*m:o+4*m+n]; p=bytes(x^k[i%4] for i,x in enumerate(p)) if m and n<100000 else p; b=b[o+4*m+n:]
            yield op,m,p
    except (EOFError,OSError) as e: yield None,type(e).__name__,b
def serve(c):
    try:
        c.settimeout(3); b=b""
        while b"\r\n\r\n" not in b:
            d=c.recv(65536)
            if not d: return
            b+=d
        h,rest=b.split(b"\r\n\r\n",1); path=h.split(b" ")[1].decode("latin1"); base=path.split("?")[0]
        shown=re.sub(rb"(Sec-WebSocket-Key: )[^\r]*",lambda m:m[1]+str(len(m[0])-19).encode(),h).replace(str(port).encode(),b"PORT")
        key=re.search(rb"(?i)sec-websocket-key: *([^\r]*)",h); acc=base64.b64encode(hashlib.sha1((key[1] if key else b"")+b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest()).decode()
        out=[f"{path} handshake {shown!r}"]
        up=f"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {acc}\r\n\r\n".encode()
        if base in H: c.sendall(H[base].replace("@",acc).encode()); steps=[F(1,b"on"),C()] if "101" in H[base] else []
        else: steps=S.get(base,[]); 
        if base not in H and not(steps and steps[0]=="with"): c.sendall(up)
        if steps and steps[0]=="with": c.sendall(up+b"".join(steps[1:])); steps=[]
        for s in steps:
            if isinstance(s,float): time.sleep(s)
            elif s=="echo":
                for op,m,p in frames(c,path,rest):
                    out.append(f"{path} got {op} {m} {p[:60]!r} {len(p)}")
                    if op is None: break
                    if op&15==8: c.sendall(F(8,p)); break
                    c.sendall(F(op&15,p))
            elif s=="reset": time.sleep(.05); c.setsockopt(socket.SOL_SOCKET,socket.SO_LINGER,struct.pack("ii",1,0)); c.close(); return
            else: c.sendall(s)
        if base.startswith("/drop"): time.sleep(.05); c.shutdown(socket.SHUT_WR)
        if steps!=["echo"]:
            for op,m,p in frames(c,path,rest): out.append(f"{path} got {op} {m} {p[:60]!r} {len(p)}")
        with lock: log.write("\n".join(out)+"\n")
    except OSError as e:
        with lock: log.write("\n".join(out)+f"\n{path} {type(e).__name__}\n")
    finally: c.close()
s=socket.socket(); s.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1); s.bind(("127.0.0.1",port)); s.listen(50)
if len(sys.argv)>3: print("\n".join(list(S)+list(H))); sys.exit()
while True: threading.Thread(target=serve,args=(s.accept()[0],),daemon=True).start()
