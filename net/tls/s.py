import ssl,socket,threading,time
def run(port,cert=None,key=None,ver=None,mode=None):
    s=socket.socket(); s.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1); s.bind(("127.0.0.1",port)); s.listen(9)
    c=None
    if cert:
        c=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(cert,key)
        if ver: c.set_ciphers("ALL:@SECLEVEL=0"); c.minimum_version=c.maximum_version=ver
    def one(k):
        try:
            if mode=="close": k.recv(5000); k.close(); return
            if mode=="reset":
                import struct; k.recv(100); k.setsockopt(socket.SOL_SOCKET,socket.SO_LINGER,struct.pack("ii",1,0)); k.close(); return
            if mode=="http": k.recv(5000); k.sendall(b"HTTP/1.1 400 Bad\r\nContent-Length: 0\r\n\r\n"); time.sleep(1); k.close(); return
            t=c.wrap_socket(k,server_side=True); t.recv(5000); t.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi"); t.close()
        except OSError: pass
    while True: threading.Thread(target=one,args=(s.accept()[0],),daemon=True).start()
L=[(18501,"self.pem","self.key"),(18502,"leaf.pem","leaf.key"),(18503,"chain.pem","leaf.key"),(18504,"old.pem","leaf.key"),(18505,"self.pem","self.key",ssl.TLSVersion.TLSv1_1),(18506,None,None,None,"close"),(18507,None,None,None,"http"),(18508,None,None,None,"reset")]
import warnings; warnings.simplefilter("ignore")
for a in L: threading.Thread(target=run,args=a,daemon=True).start()
time.sleep(12)
