import socket,threading,re
s=socket.socket(); s.setsockopt(1,2,1); s.bind(("127.0.0.1",18350)); s.listen(50)
while 1:
    c,_=s.accept(); d=b""
    while b"\r\n\r\n" not in d:
        x=c.recv(4096)
        if not x: break
        d+=x
    print(re.sub(rb"Key: [\w+/=]{24}",b"Key: K",d).decode("latin1").replace("\r\n","|"),flush=True)
    c.close()
