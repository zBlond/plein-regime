#include <windows.h>
#include <stdio.h>
BOOL CALLBACK cb(HWND h,LPARAM l){ char c[64],t[64]; RECT r; DWORD p; GetClassNameA(h,c,64); GetWindowTextA(h,t,64); GetWindowRect(h,&r); GetWindowThreadProcessId(h,&p); if(IsWindowVisible(h)||strstr(c,"Overlay")) printf("%p pid %lu %s '%s' vis %d %ld,%ld,%ld,%ld ex %lx%s\n",h,p,c,t,IsWindowVisible(h),r.left,r.top,r.right,r.bottom,GetWindowLongA(h,GWL_EXSTYLE),h==GetForegroundWindow()?" DEVANT":""); return 1;}
int main(){ EnumWindows(cb,0); return 0;}
