// Linux x86_64 static smoke client for Alpine under PRoot.
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

int main(int argc,char **argv) {
    const char *runtime=getenv("XDG_RUNTIME_DIR");
    struct sockaddr_un addr={.sun_family=AF_UNIX};
    if (!runtime || snprintf(addr.sun_path,sizeof addr.sun_path,"%s/audio.sock",runtime)>=(int)sizeof addr.sun_path)
        return 2;
    int fd=socket(AF_UNIX,SOCK_STREAM,0);
    if (connect(fd,(void *)&addr,sizeof addr)) { perror("audio.sock"); return 1; }
    int seconds=argc==2 ? atoi(argv[1]) : 1;
    if (seconds<1 || seconds>10) return 2;
    const int frames=48000*seconds;
    int16_t pcm[480];
    for (int i=0;i<frames;i+=240) {
        for (int j=0;j<240;j++) {
            int n=i+j;
            double gain=fmin(1.,fmin(n,frames-1-n)/480.);
            pcm[j*2]=pcm[j*2+1]=(int16_t)(4500*gain*sin(2*M_PI*440*n/48000));
        }
        for (size_t off=0;off<sizeof pcm;) {
            ssize_t sent=send(fd,(char*)pcm+off,sizeof pcm-off,MSG_NOSIGNAL);
            if (sent<=0) { perror("send"); return 1; }
            off+=(size_t)sent;
        }
    }
    shutdown(fd,SHUT_WR);
    char c;
    if (read(fd,&c,1)!=0) { perror("drain"); return 1; }
    printf("sent %d frames (%d bytes), 440 Hz stereo\n",frames,frames*4);
    close(fd);
    return 0;
}
