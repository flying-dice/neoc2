import socket,sys,re,subprocess,time,json
cmd=sys.argv[1:]
import threading,itertools
ports=itertools.count(int(__import__("os").environ.get("BASE","18431"))); T=threading.local(); every=[]
def server():
    if getattr(T,"p",None) and T.p.poll() is None: return
    T.port=next(ports)
    T.p=subprocess.Popen(cmd+["server.luau",str(T.port)],stdout=subprocess.DEVNULL,stderr=open(f"err{T.port}.txt","w"),stdin=subprocess.DEVNULL); every.append(T.p)
    for _ in range(200):
        try: socket.create_connection(("127.0.0.1",T.port)).close(); break
        except OSError: time.sleep(0.05)
def ask(data,wait=0.25,parts=None,shut=False):
    server(); s=socket.create_connection(("127.0.0.1",T.port)); s.settimeout(wait); out=b""; end="open"
    try:
        for d in (parts or [data]): s.sendall(d); time.sleep(0.03 if parts else 0)
        if shut: s.shutdown(socket.SHUT_WR)
        while True:
            b=s.recv(65536)
            if not b: end="closed"; break
            out+=b
    except socket.timeout: pass
    except OSError as e: end="reset"
    s.close(); time.sleep(0.03)
    if T.p.poll() is not None: end+=" server ended "+str(T.p.poll())+" "+open(f"err{T.port}.txt").read()[-150:].replace("\n","|")
    return out,end
G=lambda path,h="",m="GET",v="1.1":f"{m} {path} HTTP/{v}\r\nHost: a\r\n{h}\r\n".encode()
C={}
for n in re.findall(r'\["(/\w+)"\] = function',open("server.luau").read()):
    if n!="/stop": C["get "+n]=G(n)
for n in ["/string","/empty","/status204","/body","/error"]: C["head "+n]=G(n,m="HEAD")
for q in ["?","?a","?a=","?=b","?a=1&b=2","?a=1&a=2","?a=%41%2","?a=%zz","?a+b=c+d","?%61=1","?a=b=c","?a&b=1","?&&","?a=1#x","?a=%","?a=%00b","?a=%e4%f6","?A=1&a=2","??a=1","?a=1?b=2","?a=1&","?a=1&&b=2","?ab=1&a=2"]: C["query "+q]=G("/q"+q)
for u in ["/","/%41","//a//b","/a/../b","/a b","*","http://x/y?z=1","/ä","a","/a#b","/;x","/?"]: C["path "+u]=f"GET {u} HTTP/1.1\r\nHost: a\r\n\r\n".encode()
for m in ["get","PUT","POST","DELETE","OPTIONS","PATCH","CONNECT","TRACE","FOO","pOsT","A-B",""]: C["method "+m]=G("/m",m=m)
C.update({
"header twice":G("/h","X: 1\r\nX: 2\r\n"),"header case":G("/h","X-aB: Cd\r\n"),"header empty":G("/h","X:\r\n"),"header spaces":G("/h","X:   a b  \r\n"),"header tab":G("/h","X:\ta\t\r\n"),"header bytes":G("/h","X: \xe4\x01\r\n"),
"header space in name":G("/h","X y: 1\r\n"),"header space before colon":G("/h","X : 1\r\n"),"header no colon":G("/h","Xy\r\n"),"header folded":G("/h","X: a\r\n b\r\n"),"header lf":b"GET /h HTTP/1.1\nHost: a\n\n",
"header empty name":G("/h",": a\r\n"),"headers 40":G("/h","".join(f"H{i}: {i}\r\n" for i in range(40))),"headers 60":G("/h","".join(f"H{i}: {i}\r\n" for i in range(60))),"headers 110":G("/h","".join(f"H{i}: {i}\r\n" for i in range(110))),
"header 3000":G("/h","X: "+"a"*3000+"\r\n"),"header 5000":G("/h","X: "+"a"*5000+"\r\n"),"header 20000":G("/h","X: "+"a"*20000+"\r\n"),
"no host":b"GET /h HTTP/1.1\r\n\r\n","two hosts":b"GET /h HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n","empty host":b"GET /h HTTP/1.1\r\nHost:\r\n\r\n",
"http 1.0":G("/h",v="1.0"),"http 1.0 keep":G("/h","Connection: keep-alive\r\n",v="1.0"),"http 1.0 no host":b"GET /h HTTP/1.0\r\n\r\n","http 0.9":b"GET /h\r\n\r\n","http 2.0":G("/h",v="2.0"),"http 1.2":G("/h",v="1.2"),"http lower":b"GET /h http/1.1\r\nHost: a\r\n\r\n",
"close":G("/string","Connection: close\r\n"),"close upper":G("/string","Connection: Close\r\n"),"pipeline":G("/string")+G("/empty")+G("/x"),"pipeline yield":G("/yield")+G("/string"),"garbage":b"\x16\x03\x01\r\n\r\n","only line ends":b"\r\n\r\nGET /h HTTP/1.1\r\nHost: a\r\n\r\n",
"body":G("/b","Content-Length: 5\r\n","POST")+b"a\0b\r\n","body get":G("/b","Content-Length: 2\r\n")+b"ab","body short":G("/b","Content-Length: 5\r\n","POST")+b"ab","body long":G("/b","Content-Length: 1\r\n","POST")+b"ab","length word":G("/b","Content-Length: x\r\n","POST"),"length minus":G("/b","Content-Length: -1\r\n","POST"),"length plus":G("/b","Content-Length: +1\r\n","POST")+b"a","length twice":G("/b","Content-Length: 1\r\nContent-Length: 1\r\n","POST")+b"a","length twice other":G("/b","Content-Length: 1\r\nContent-Length: 2\r\n","POST")+b"ab","length huge":G("/b","Content-Length: 99999999999999999999\r\n","POST"),"length list":G("/b","Content-Length: 1, 1\r\n","POST")+b"a","length empty":G("/b","Content-Length:\r\n","POST"),
"chunked":G("/b","Transfer-Encoding: chunked\r\n","POST")+b"2\r\nab\r\n3;x=y\r\ncde\r\n0\r\n\r\n","chunked upper":G("/b","Transfer-Encoding: Chunked\r\n","POST")+b"2\r\nab\r\n0\r\n\r\n","chunked trailer":G("/b","Transfer-Encoding: chunked\r\n","POST")+b"2\r\nab\r\n0\r\nX: y\r\n\r\n","chunked bad":G("/b","Transfer-Encoding: chunked\r\n","POST")+b"zz\r\nab\r\n0\r\n\r\n","chunked and length":G("/b","Transfer-Encoding: chunked\r\nContent-Length: 3\r\n","POST")+b"2\r\nab\r\n0\r\n\r\n","gzip chunked":G("/b","Transfer-Encoding: gzip, chunked\r\n","POST")+b"2\r\nab\r\n0\r\n\r\n","te other":G("/b","Transfer-Encoding: gzip\r\n","POST")+b"2\r\nab\r\n0\r\n\r\n","chunk hex":G("/b","Transfer-Encoding: chunked\r\n","POST")+b"A\r\n0123456789\r\n0a\r\n0123456789\r\n0\r\n\r\n",
"expect":G("/b","Content-Length: 2\r\nExpect: 100-continue\r\n","POST")+b"ab","upgrade":G("/u","Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n"),
})
bad=b"X: y\r\n\r\n"
C.update({"pipeline bad":G("/string")+bad,"pipeline two bad":G("/string")+G("/empty")+bad,"pipeline large bad":G("/large")+bad,"pipeline string large bad":G("/string")+G("/large")+bad,"pipeline yield bad":G("/yield")+bad,"pipeline string half":G("/string")+b"GET /st","pipeline close more":G("/string","Connection: close\r\n")+G("/empty"),"pipeline version":G("/string")+G("/h",v="1.0"),"pipeline host":G("/string")+b"GET /h HTTP/1.1\r\n\r\n"})
P={"parts then bad":[G("/string"),bad],"parts":[b"GE",b"T /p HTTP/1.1\r\nHo",b"st: a\r\nContent-Length: 4\r\n\r\na",b"bc",b"d"],"parts chunked":[G("/b","Transfer-Encoding: chunked\r\n","POST")+b"2\r",b"\nab\r\n",b"0\r\n\r",b"\n"],"slow yield then close":[G("/yield")]}
from concurrent.futures import ThreadPoolExecutor
def norm(b): return re.sub(rb"(\r\n[Dd]ate: )[^\r]*",rb"\1X",b)
def one(k):
    if k in P: r=ask(None,parts=P[k])
    else: r=ask(C[k])
    b=norm(r[0]); return f"{k} => {r[1]} {b[:700]!r}{'' if len(b)<700 else ' ... '+str(len(b))}"
res=[one(k) for k in list(C)+list(P)] if False else None
with ThreadPoolExecutor(12) as e: res=list(e.map(one,list(C)+list(P)))
print("half closed =>",ask(G("/string"),shut=True)[1], norm(ask(G("/yield"),shut=True)[0]))
print("\n".join(res)); [p.kill() for p in every]
