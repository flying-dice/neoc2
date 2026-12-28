import socket,threading,time
def h(c):
    d=c.recv(9999); p=d.split(b" ")[1].decode() if d else ""
    if p=="/keep": c.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nab"); time.sleep(1)
    if p=="/late": c.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nab"); time.sleep(.1); c.sendall(b"more"); time.sleep(1)
    if p=="/drop": c.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nab"); time.sleep(.1)
    if p=="/close": c.sendall(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\nab"); time.sleep(.2)
    if p=="/until": c.sendall(b"HTTP/1.1 200 OK\r\n\r\nab")
    if p=="/302": c.sendall(b"HTTP/1.1 302 X\r\nLocation: /keep\r\nContent-Length: 2\r\n\r\nab"); time.sleep(1)
    if p=="/500": c.sendall(b"HTTP/1.1 500 X\r\nContent-Length: 2\r\n\r\nab"); time.sleep(1)
    c.close()
s=socket.socket(); s.setsockopt(1,2,1); s.bind(("127.0.0.1",18360)); s.listen(20)
while 1: threading.Thread(target=h,args=(s.accept()[0],),daemon=True).start()
