// X11 key-to-paint latency sampler. Run on an isolated display with the target
// focused, fully visible and already on a scratch thread. Output is in ms.
#include <X11/Xlib.h>
#include <X11/Xutil.h>
#include <X11/keysym.h>
#include <X11/extensions/XTest.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <stdlib.h>

static Display *display;
static Window window;
static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000.0 + t.tv_nsec / 1000000.0;
}

static void key(KeySym sym, int control) {
    int ctrl = XKeysymToKeycode(display, XK_Control_L);
    int code = XKeysymToKeycode(display, sym);
    if (control) XTestFakeKeyEvent(display, ctrl, True, 0);
    XTestFakeKeyEvent(display, code, True, 0);
    XTestFakeKeyEvent(display, code, False, 0);
    if (control) XTestFakeKeyEvent(display, ctrl, False, 0);
    XFlush(display);
}

struct region {int x,y,w,h;};
static XImage *read_pixels(struct region r) {
    return XGetImage(display, window, r.x, r.y, r.w, r.h, AllPlanes, ZPixmap);
}

static double latency(KeySym sym, int control, struct region r) {
    XImage *before = read_pixels(r);
    double start = now(), elapsed = 0;
    key(sym, control);
    while (elapsed < 1500) {
        XImage *after = read_pixels(r);
        elapsed = now() - start;
        int changes = 0;
        for (int y=0; y<r.h && changes<60; y+=2)
            for (int x=0; x<r.w && changes<60; x+=2) {
                long a = XGetPixel(before,x,y) & 255;
                long b = XGetPixel(after,x,y) & 255;
                changes += labs(a-b) >= 16;
            }
        XDestroyImage(after);
        if (changes>=60) break;
        usleep(500);
    }
    XDestroyImage(before);
    return elapsed;
}

int main(int argc,char **argv) {
    if(argc!=3) return 1;
    display=XOpenDisplay(NULL);
    if(!display) return 1;
    window=strtoul(argv[1],NULL,0);
    struct entry {char *name;KeySym key;struct region area;};
    struct entry actions[] = {
        {"palette",XK_k,{276,201,320,115}},
        {"settings",XK_comma,{53,85,195,182}},
        {"sidebar",XK_b,{8,10,160,90}},
    };
    puts("action,pair,open_ms,close_ms");
    for(unsigned i=0;i<sizeof(actions)/sizeof(*actions);++i) {
        struct entry action=actions[i];
        for(int pair=0; pair<atoi(argv[2]);++pair){
            Window focused;int revert;
            XGetInputFocus(display,&focused,&revert);
            if(focused!=window) {fprintf(stderr,"Window lost focus\n");return 1;}
            usleep(360000);
            double a=latency(action.key,1,action.area);
            usleep(360000);
            double b=latency(action.key==XK_b?XK_b:XK_Escape,action.key==XK_b,action.area);
            printf("%s,%d,%.3f,%.3f\n",action.name,pair,a,b);
            fflush(stdout);
        }
    }
    XCloseDisplay(display);
}
