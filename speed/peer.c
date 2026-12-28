// The other side for the network scripts, so that only one of the runtimes is measured.
// peer serve                     answers HTTP on a free port, prints the port
// peer http PORT CONNS REQUESTS  asks a server, each connection REQUESTS times, prints milliseconds
// peer ws PORT CONNS MESSAGES    the same with WebSocket messages that the server sends back
#include <arpa/inet.h>
#include <netinet/tcp.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
static int port, count, ws;
static void nodelay(int s){int one=1;setsockopt(s,IPPROTO_TCP,TCP_NODELAY,&one,sizeof one);}
static void all(int s,const char*b,size_t n){while(n){ssize_t w=write(s,b,n);if(w<=0)exit(3);b+=w;n-=w;}}
static void *answer(void*p){int s=(int)(long)p;char b[65536];size_t n=0;nodelay(s);
 for(;;){ssize_t r=read(s,b+n,sizeof b-n-1);if(r<=0)break;n+=r;b[n]=0;if(strstr(b,"\r\n\r\n")){all(s,"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\npears",43);n=0;}}
 close(s);return 0;}
static void need(int s,char*b,size_t*n,size_t want){while(*n<want){ssize_t r=read(s,b+*n,65536-*n);if(r<=0){fprintf(stderr,"closed\n");exit(4);}*n+=r;}}
static void *ask(void*p){(void)p;int s=socket(AF_INET,SOCK_STREAM,0);struct sockaddr_in a={.sin_family=AF_INET,.sin_port=htons(port)};a.sin_addr.s_addr=htonl(INADDR_LOOPBACK);
 if(connect(s,(void*)&a,sizeof a)){perror("connect");exit(5);}nodelay(s);char*b=malloc(65537);size_t n=0;
 if(ws){const char*h="GET / HTTP/1.1\r\nHost: a\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";all(s,h,strlen(h));
  for(;;){need(s,b,&n,n+1);b[n]=0;if(strstr(b,"\r\n\r\n"))break;}n=0;
  char m[2+4+100]={(char)0x81,(char)(0x80|100)};memset(m+6,'a',100);
  for(int i=0;i<count;i++){all(s,m,sizeof m);need(s,b,&n,102);n=0;}
 }else{const char*q="GET /pears HTTP/1.1\r\nHost: a\r\n\r\n";size_t ql=strlen(q);
  for(int i=0;i<count;i++){all(s,q,ql);n=0;for(;;){need(s,b,&n,n+1);b[n]=0;char*e=strstr(b,"\r\n\r\n");if(e){char*c=strcasestr(b,"content-length: ");size_t len=c&&c<e?atoi(c+16):0;need(s,b,&n,e+4-b+len);break;}}}}
 close(s);return 0;}
int main(int c,char**v){
 if(!strcmp(v[1],"serve")){int l=socket(AF_INET,SOCK_STREAM,0);struct sockaddr_in a={.sin_family=AF_INET};a.sin_addr.s_addr=htonl(INADDR_LOOPBACK);socklen_t z=sizeof a;bind(l,(void*)&a,z);listen(l,512);getsockname(l,(void*)&a,&z);printf("%d\n",ntohs(a.sin_port));fflush(stdout);
  for(;;){pthread_t t;long s=accept(l,0,0);pthread_create(&t,0,answer,(void*)s);pthread_detach(t);}}
 ws=!strcmp(v[1],"ws");port=atoi(v[2]);int conns=atoi(v[3]);count=atoi(v[4]);pthread_t t[256];struct timespec x,y;clock_gettime(CLOCK_MONOTONIC,&x);
 for(int i=0;i<conns;i++)pthread_create(t+i,0,ask,0);for(int i=0;i<conns;i++)pthread_join(t[i],0);
 clock_gettime(CLOCK_MONOTONIC,&y);printf("%.2f\n",(y.tv_sec-x.tv_sec)*1e3+(y.tv_nsec-x.tv_nsec)/1e6);}
