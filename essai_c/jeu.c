// Une fenêtre comme celle de Minecraft : vraie bibliothèque GLFW, F11 = plein écran exclusif.
#include <windows.h>
#include <stdio.h>
typedef void GLFWwindow; typedef void GLFWmonitor;
typedef struct { int width,height,r,g,b,refresh; } GLFWvidmode;
static int (*init)(void); static GLFWwindow*(*create)(int,int,const char*,GLFWmonitor*,GLFWwindow*);
static void (*ctx)(GLFWwindow*); static void (*swap)(GLFWwindow*); static void (*poll)(void); static int (*closing)(GLFWwindow*);
static GLFWmonitor*(*prim)(void); static const GLFWvidmode*(*mode)(GLFWmonitor*); static void (*setmon)(GLFWwindow*,GLFWmonitor*,int,int,int,int,int);
static GLFWmonitor*(*getmon)(GLFWwindow*); static void (*getpos)(GLFWwindow*,int*,int*); static void (*getsize)(GLFWwindow*,int*,int*);
typedef void(*keyfn)(GLFWwindow*,int,int,int,int); static keyfn(*setkey)(GLFWwindow*,keyfn);
typedef void(*szfn)(GLFWwindow*,int,int); static szfn(*setsz)(GLFWwindow*,szfn);
static int x,y,w,h; static FILE*out;
static void key(GLFWwindow*g,int k,int s,int a,int m){ if(a!=1)return; fprintf(out,"touche %d\n",k); fflush(out);
 if(k==300){ if(getmon(g)) setmon(g,NULL,x,y,w,h,0); else { getpos(g,&x,&y); getsize(g,&w,&h); const GLFWvidmode*v=mode(prim()); setmon(g,prim(),0,0,v->width,v->height,v->refresh);} fprintf(out,"jeu : plein écran exclusif %s\n",getmon(g)?"oui":"non"); fflush(out);} }
static void sz(GLFWwindow*g,int a,int b){ fprintf(out,"taille %d x %d\n",a,b); fflush(out);}
int main(void){ out=fopen("jeu.txt","w"); HMODULE d=LoadLibraryA("glfw3.dll"); if(!d){fprintf(out,"pas de dll %lu\n",GetLastError());return 1;}
#define F(v,n) v=(void*)GetProcAddress(d,n)
 F(init,"glfwInit");F(create,"glfwCreateWindow");F(ctx,"glfwMakeContextCurrent");F(swap,"glfwSwapBuffers");F(poll,"glfwPollEvents");F(closing,"glfwWindowShouldClose");F(prim,"glfwGetPrimaryMonitor");F(mode,"glfwGetVideoMode");F(setmon,"glfwSetWindowMonitor");F(getmon,"glfwGetWindowMonitor");F(getpos,"glfwGetWindowPos");F(getsize,"glfwGetWindowSize");F(setkey,"glfwSetKeyCallback");F(setsz,"glfwSetFramebufferSizeCallback");
 init(); GLFWwindow*g=create(854,480,"Minecraft",NULL,NULL); if(!g){fprintf(out,"pas de fenêtre\n");return 1;} ctx(g); setkey(g,key); setsz(g,sz);
 void(*col)(float,float,float,float)=(void*)GetProcAddress(LoadLibraryA("opengl32.dll"),"glClearColor"); void(*clr)(unsigned)=(void*)GetProcAddress(LoadLibraryA("opengl32.dll"),"glClear");
 while(!closing(g)){ col(0.2f,0.5f,0.3f,1); clr(0x4000); swap(g); poll(); Sleep(30);} return 0; }
