# Raw server: path selects a canned answer; /echo gives the request back as the body
import socket,threading,sys,time
port=int(sys.argv[1])
R=lambda h,b=b"",s="200 OK":f"HTTP/1.1 {s}\r\n{h}Content-Length: {len(b)}\r\n\r\n".encode()+b
import gzip,zlib
A={
"/plain":R("",b"hi"),"/empty":R(""),"/204":b"HTTP/1.1 204 No Content\r\n\r\n","/304":b"HTTP/1.1 304 Not Modified\r\n\r\n","/404":R("",b"no","404 Not Found"),"/500":R("",b"no","500 X"),"/299":R("",b"","299 X"),"/300":R("",b"","300 X"),"/199":b"HTTP/1.1 199 X\r\n\r\n"+R("",b"after"),
"/100":b"HTTP/1.1 100 Continue\r\nA: 1\r\n\r\n"+R("B: 2\r\n",b"after"),"/103":b"HTTP/1.1 103 Early\r\nA: 1\r\n\r\n"+R("B: 2\r\n",b"after"),"/999":R("",b"","999 X"),"/1000":R("",b"","1000 X"),"/99":R("",b"","99 X"),"/20":R("",b"","20 X"),"/nostatus":b"HTTP/1.1\r\n\r\n","/noreason":b"HTTP/1.1 200\r\nContent-Length: 1\r\n\r\na",
"/two":R("X-A: 1\r\nx-a: 2\r\nX-A: 3\r\n"),"/names":R("X-aB: c\r\nY:\r\nZ:   a b  \r\nT:\ta\t\r\n"),"/bytes":R("").replace(b"\r\nContent",b"\r\nX: \xe4\r\nContent"),"/folded":R("X: a\r\n  b\r\n"),"/nocolon":R("Xyz\r\n",b"q"),"/spacename":R("X y: 1\r\nZ : 2\r\n",b"q"),"/cookies":R("Set-Cookie: a=1\r\nSet-Cookie: b=2\r\n"),
"/nul":R("").replace(b"\r\nContent",b"\r\nX: a\0b\r\nContent"),"/lf":b"HTTP/1.1 200 OK\nA: b\nContent-Length: 1\n\nz","/binary":R("",bytes(range(256))),
"/chunked":b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n3;x=y\r\ncde\r\n0\r\n\r\n","/trailer":b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nTrailer: X\r\n\r\n2\r\nab\r\n0\r\nX: y\r\n\r\n","/chunkbad":b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nab\r\n","/chunkcut":b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nab","/both":b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 1\r\n\r\n2\r\nab\r\n0\r\n\r\n",
"/untilclose":b"HTTP/1.1 200 OK\r\n\r\nall of it","/short":b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc","/long":b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nabc","/lengthword":b"HTTP/1.1 200 OK\r\nContent-Length: x\r\n\r\nabc","/lengthminus":b"HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\nabc","/lengthtwo":b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nabc","/lengthhuge":b"HTTP/1.1 200 OK\r\nContent-Length: 99999999999999999999\r\n\r\nabc",
"/nothing":b"","/garbage":b"hello\r\n\r\n","/http09":b"<html>","/http10":b"HTTP/1.0 200 OK\r\n\r\nold","/http2":b"HTTP/2 200 \r\n\r\nx","/http12":b"HTTP/1.2 200 OK\r\n\r\nx","/http3":b"HTTP/3.0 200 OK\r\n\r\nx","/headercut":b"HTTP/1.1 200 OK\r\nA: b\r\n",
"/gzip":R("Content-Encoding: gzip\r\n",b"zipped"),"/teencoding":b"HTTP/1.1 200 OK\r\nTransfer-Encoding: foo\r\n\r\nabc","/tegzip":b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\n"+gzip.compress(b"x"),
"/bigheader":R("X: "+"a"*110000+"\r\n"),"/manyheaders":R("".join(f"H{i}: {i}\r\n" for i in range(6000))),
}
def loc(code,to): return R(f"Location: {to}\r\nFrom: r\r\n",b"moved",f"{code} X")
for c in (301,302,303,307,308,300,304,305,306): A[f"/r{c}"]=loc(c,"/echo")
for n,t in {"rel":"echo","dot":"../echo","abs":f"http://127.0.0.1:{port}/echo","other":f"http://localhost:{port}/echo","noscheme":f"//127.0.0.1:{port}/echo","ftp":"ftp://127.0.0.1/x","file":"file:///etc/hostname","empty":"","query":"?a=1","frag":"/echo#f","space":"/echo a b","loop":"/rloop","bad":"http://[","chain":"/r302","user":f"http://u:p@127.0.0.1:{port}/echo","utf":"/echo/ä"}.items(): A["/r"+n]=loc(302,t)
def serve(c):
    try:
        c.settimeout(3); n=0
        while True:
            b=b""
            while b"\r\n\r\n" not in b:
                d=c.recv(65536)
                if not d: return
                b+=d
            h,rest=b.split(b"\r\n\r\n",1); L=0
            for l in h.split(b"\r\n")[1:]:
                if l.lower().startswith(b"content-length:"): L=int(l.split(b":")[1])
            if b"100-continue" in h.lower(): c.sendall(b"HTTP/1.1 100 Continue\r\n\r\n")
            while len(rest)<L: rest+=c.recv(65536)
            path=h.split(b" ")[1].split(b"?")[0].decode("latin1"); 
            if path.startswith("http"): path="/echo"
            n+=1
            if path=="/slow": time.sleep(0.3)
            if path=="/reset":
                import struct; c.setsockopt(socket.SOL_SOCKET,socket.SO_LINGER,struct.pack("ii",1,0)); return
            if path in A:
                c.sendall(A[path])
                if path in("/untilclose","/short","/chunkcut","/nothing","/garbage","/http09","/http10","/lengthword","/lengthminus","/lengthhuge","/lengthtwo","/http2","/http12","/http3","/headercut","/teencoding","/tegzip","/nostatus"): return
            else: c.sendall(R("",f"#{n} ".encode()+h+b"\r\n\r\n"+rest[:3000]))
    except OSError: pass
    finally: c.close()
s=socket.socket(); s.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1); s.bind(("127.0.0.1",port)); s.listen(50)
if len(sys.argv)>2: print("\n".join(A)); sys.exit()
while True: threading.Thread(target=serve,args=(s.accept()[0],),daemon=True).start()
