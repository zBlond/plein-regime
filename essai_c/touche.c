#include <windows.h>
#include <stdio.h>
/* Met la fausse fenêtre devant, puis appuie sur F11 comme un clavier. */
int main(void){ HWND w=FindWindowA("GLFW30",NULL); INPUT i[2]={0}; int k;
 i[0].type=i[1].type=INPUT_KEYBOARD; i[0].ki.wVk=i[1].ki.wVk=VK_MENU; i[1].ki.dwFlags=KEYEVENTF_KEYUP; SendInput(1,&i[0],sizeof(INPUT)); SetForegroundWindow(w); SendInput(1,&i[1],sizeof(INPUT)); Sleep(700);
 for(k=0;k<2;k++){ i[k].ki.wVk=VK_F11; i[k].ki.wScan=0x57; } 
 printf("devant %d, envoi %u", GetForegroundWindow()==w, SendInput(2,i,sizeof(INPUT))); return 0; }
