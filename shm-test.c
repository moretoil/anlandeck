#define _GNU_SOURCE
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <unistd.h>
#include <stdio.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

enum { W=640, H=360, BYTES=W*H*4, REG=2, COMP, WM, SHM, OUT, SEAT, POINTER, TOUCH, KEYBOARD, POOL, BUF, SECOND, SURF, XDG, TOP, FRAME };
static int sock, busy[2], next, ready, waiting;
static uint32_t *pixels, count;

static void check(int ok, const char *msg) {
    if (!ok) { perror(msg); exit(1); }
}

static void request(unsigned id, unsigned op, void *args, size_t len, int fd) {
    uint32_t header[] = {id, ((len+8)<<16) | op};
    struct iovec vec[] = {{header,8},{args,len}};
    struct msghdr msg = {.msg_iov=vec,.msg_iovlen=2};
    char control[CMSG_SPACE(sizeof(int))] = {0};
    if (fd >= 0) {
        msg.msg_control = control;
        msg.msg_controllen = sizeof control;
        struct cmsghdr *c = CMSG_FIRSTHDR(&msg);
        c->cmsg_level = SOL_SOCKET;
        c->cmsg_type = SCM_RIGHTS;
        c->cmsg_len = CMSG_LEN(sizeof(int));
        memcpy(CMSG_DATA(c), &fd, sizeof fd);
    }
    check(sendmsg(sock,&msg,MSG_NOSIGNAL)==(ssize_t)(8+len),"sendmsg");
}
#define SEND(id,op,...) do { uint32_t args[]={__VA_ARGS__}; request(id,op,args,sizeof args,-1); } while(0)

static void bind_global(unsigned global, const char *name, unsigned id) {
    uint32_t data[16]={global,strlen(name)+1};
    check(global!=0,"missing global");
    memcpy(data+2,name,data[1]);
    unsigned words = (data[1]+3)/4;
    data[2+words] = id==OUT ? 2 : 1;
    data[3+words] = id;
    request(REG,0,data,(4+words)*4,-1);
}

static int cx=-1, cy;
static void position(const char *kind, int32_t x, int32_t y) {
    cx=x/256;
    cy=y/256;
    printf("%s x=%.2f y=%.2f\n",kind,x/256.,y/256.);
}

static void draw(void) {
    if (!ready || waiting || busy[next]) return;
    uint32_t *p = pixels + next*W*H;
    const uint32_t colors[] = {0xffff0000,0xff00ff00,0xff0000ff,0xffffff00};
    int left = cx<0 ? count*4 % (W-32) : (cx<16 ? 0 : cx>W-16 ? W-32 : cx-16);
    int top = cx<0 ? 164 : (cy<16 ? 0 : cy>H-16 ? H-32 : cy-16);
    for (int y=0; y<H; ++y) {
        for (int x=0; x<W; ++x)
            p[y*W+x] = colors[x/(W/4)];
        if (y>=top && y<top+32)
            memset(p+y*W+left,255,32*4);
    }
    SEND(SURF,1,BUF+next,0,0);
    SEND(SURF,2,0,0,W,H);
    SEND(SURF,3,FRAME);
    SEND(SURF,6);
    busy[next]=1;
    next ^= 1;
    waiting=1;
}

int main(void) {
    setbuf(stdout,NULL);
    struct sockaddr_un addr = {.sun_family=AF_UNIX};
    const char *dir=getenv("XDG_RUNTIME_DIR"), *name=getenv("WAYLAND_DISPLAY");
    check(dir && name && snprintf(addr.sun_path,sizeof addr.sun_path,"%s/%s",dir,name)<(int)sizeof addr.sun_path,"runtime");
    sock=socket(AF_UNIX,SOCK_STREAM,0);
    check(connect(sock,(void*)&addr,sizeof addr)==0,"connect");
    SEND(1,1,REG);
    SEND(1,0,COMP);
    int mapped=0;
    unsigned globals[SEAT+1]={0};
    uint32_t start=0, frames=0;
    for (;;) {
        uint32_t header[2], data[16384]={0};
        check(recv(sock,header,8,MSG_WAITALL)==8,"header");
        unsigned id=header[0], op=header[1]&65535, len=(header[1]>>16)-8;
        check(len<=65524 && recv(sock,data,len,MSG_WAITALL)==len,"payload");
        if (id==1 && op==0) {
            fprintf(stderr,"protocol error %u/%u: %s\n",data[0],data[1],(char*)(data+3));
            return 1;
        } else if (id==REG && op==0) {
            const char *iface=(char*)(data+2);
            if (!strcmp(iface,"wl_compositor")) globals[COMP]=data[0];
            if (!strcmp(iface,"wl_output")) globals[OUT]=data[0];
            if (!strcmp(iface,"wl_seat")) globals[SEAT]=data[0];
            if (!strcmp(iface,"wl_shm")) globals[SHM]=data[0];
            if (!strcmp(iface,"xdg_wm_base")) globals[WM]=data[0];
        } else if (id==WM && op==0 && mapped) {
            SEND(WM,3,data[0]);
        } else if (id==1 && op==1 && data[0]==COMP && !mapped) {
            // Reuse the sync ID only after delete_id, allocating in wire order.
            bind_global(globals[COMP],"wl_compositor",COMP);
            bind_global(globals[WM],"xdg_wm_base",WM);
            bind_global(globals[SHM],"wl_shm",SHM);
            bind_global(globals[OUT],"wl_output",OUT);
            bind_global(globals[SEAT],"wl_seat",SEAT);
            SEND(SEAT,0,POINTER);
            SEND(SEAT,2,TOUCH);
            SEND(SEAT,1,KEYBOARD);
            int fd=syscall(SYS_memfd_create,"mvp-shm",1);
            check(fd>=0 && ftruncate(fd,2*BYTES)==0,"memfd");
            pixels=mmap(NULL,2*BYTES,PROT_READ|PROT_WRITE,MAP_SHARED,fd,0);
            check(pixels!=MAP_FAILED,"mmap");
            uint32_t pool[]={POOL,2*BYTES};
            request(SHM,0,pool,sizeof pool,fd);
            close(fd);
            for (int i=0;i<2;i++) {
                SEND(POOL,0,BUF+i,i*BYTES,W,H,W*4,0);
            }
            SEND(COMP,0,SURF);
            SEND(WM,2,XDG,SURF);
            SEND(XDG,1,TOP);
            SEND(SURF,6);
            mapped=1;
        } else if (id==OUT && op==1) {
            printf("mode %ux%u %u mHz flags=%u\n",data[1],data[2],data[3],data[0]);
        } else if (id==OUT && op==3) {
            printf("scale=%u\n",data[0]);
        } else if (id==OUT && op==2) {
            puts("output done");
        } else if (id==SEAT && op==0) {
            printf("capabilities=%u\n",data[0]);
        } else if (id==POINTER && op==0) {
            position("enter",data[2],data[3]);
        } else if (id==POINTER && op==2) {
            position("motion",data[1],data[2]);
        } else if (id==POINTER && op==3) {
            printf("button=%u state=%u\n",data[2],data[3]);
        } else if (id==TOUCH && op==0) {
            position("touch down",data[4],data[5]);
        } else if (id==TOUCH && op==2) {
            position("touch move",data[2],data[3]);
        } else if (id==TOUCH && op==1) {
            printf("touch up %u\n",data[2]);
        } else if (id==KEYBOARD && op==3) {
            printf("key=%u state=%u\n",data[2],data[3]);
        } else if (id==XDG && op==0) {
            SEND(XDG,4,data[0]);
            ready=1;
        } else if (id==TOP && op==1) {
            return 0;
        } else if (id==BUF || id==SECOND) {
            busy[id-BUF]=0;
        } else if (id==FRAME && mapped) {
            if (!count) start=data[0];
            else frames++;
            count++;
            uint32_t elapsed=data[0]-start;
            if (elapsed>=1000) {
                printf("done=%u time=%u FPS=%.2f\n",count,data[0],frames*1000.0/elapsed);
                frames=0;
                start=data[0];
            }
        } else if (id==1 && op==1 && data[0]==FRAME) {
            waiting=0;
        }
        draw();
    }
}
