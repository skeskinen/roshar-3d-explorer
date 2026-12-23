"""Trace the mountain mask from the official Roshar map into world/terrain/mountains.bin.

Run from the repository root (needs numpy, Pillow and the git-ignored illustrations/):

    python3 tools/trace-map/trace.py

The coloured Rhythm of War map is registered to the endpaper map, which defines the world frame,
with an affine fit over city dots and then by matching the coasts of both. This script also made the
first coastline and the named rivers; coast.py has replaced that part, which is in the git history.
The regions of interest below only keep coastlines and labels out; outlines come from the drawing.
"""
import struct, zlib
import numpy as np
from PIL import Image, ImageDraw
from coast import paint, parts
R='illustrations/04-rhythm-of-war/maps/map_of_roshar.jpg';E='illustrations/02-words-of-radiance/maps/endpaper_map_of_roshar.jpg'
N='Rall,Kasitor,Eila,Kurth,Panatham,FuNamir,Zawfix,Azimir,Berizhet,Sesemalex,Icewater,RuParat,Elanar,Valath,Silnasen,Vedenar,Dumadari,Karanak,Kharbranth,Northgrip,Mourn,Revolar,Kholinar,Varikev,Shulin,Rathalas,DawnShadow,NewNatanan,ShallowCrypts'.split(',')
r=[(604,214),(500,312),(519,430),(805,310),(676,523),(914,580),(843,644),(717,730),(575,748),(688,804),(454,863),(996,472),(1126,519),(1222,564),(1123,686),(1187,737),(1246,738),(1298,776),(1107,834),(1254,363),(1463,379),(1440,478),(1492,538),(1640,450),(1581,554),(1471,667),(1673,679),(1716,827),(1546,959)]
e=[(619,379),(519,470),(537,581),(808,469),(686,671),(911,725),(844,784),(724,866),(590,884),(697,935),(477,992),(988,622),(1112,665),(1203,709),(1109,824),(1170,873),(1225,873),(1274,910),(1094,966),(1233,519),(1431,534),(1410,628),(1458,685),(1598,600),(1542,700),(1438,806),(1630,818),(1670,958),(1510,1082)]
def refine(path,pts):
    a=np.asarray(Image.open(path).convert('RGB')).astype(float);s=a.shape[1]/1900;out=[]
    m=np.minimum(a[...,0],a[...,1])-0.6*a[...,2]
    rad=5.5*s
    # matched filter: bright disc with dark ring
    k=int(rad*2);yy,xx=np.mgrid[-k:k+1,-k:k+1];d=np.hypot(xx,yy)
    disc=(d<=rad*.8);ring=(d>rad*.95)&(d<rad*1.5);K=disc/disc.sum()-ring/ring.sum()
    for p in pts:
        if p is None: out.append(None);continue
        cx,cy=int(p[0]*s),int(p[1]*s);best=(-1e9,)
        for y in range(cy-9,cy+10):
            for x in range(cx-9,cx+10):
                v=(m[y-k:y+k+1,x-k:x+k+1]*K).sum()
                if v>best[0]: best=(v,x,y)
        out.append((best[1]+.5,best[2]+.5))
    return out
rr,ee=refine(R,r),refine(E,e)
def km(p): return np.array([(p[0]-120)/1800*5242.88,(1-(p[1]-240)/1080)*3145.728])
def fit(src):
    I=[i for i,v in enumerate(src) if v];return np.array([src[i] for i in I]),np.array([km(ee[i]) for i in I]),I
Gw,Gh=1280,768; cell=4.096
p,q,_=fit(rr); A=np.linalg.lstsq(np.c_[p,np.ones(len(p))],q,rcond=None)[0]   # px->km (north up)
inv=np.linalg.inv(np.vstack([A.T,[0,0,1]]))
def blur(a,r):
    k=np.exp(-.5*(np.arange(-3*r,3*r+1)/r)**2);k/=k.sum()
    f=lambda v:np.convolve(np.pad(v,3*r,mode='edge'),k,'valid')
    return np.apply_along_axis(f,1,np.apply_along_axis(f,0,a))
def warp(img,M,ss=2):  # sample image into grid (row0=north), ss supersample
    X=(np.arange(Gw*ss)+.5)/ss*cell;Y=3145.728-(np.arange(Gh*ss)+.5)/ss*cell
    X,Y=np.meshgrid(X,Y);u=M[0,0]*X+M[0,1]*Y+M[0,2]-.5;v=M[1,0]*X+M[1,1]*Y+M[1,2]-.5
    u=np.clip(u,0,img.shape[1]-1.01);v=np.clip(v,0,img.shape[0]-1.01);i,j=u.astype(int),v.astype(int);s,t=u-i,v-j
    o=(img[j,i]*(1-s)*(1-t)+img[j,i+1]*s*(1-t)+img[j+1,i]*(1-s)*t+img[j+1,i+1]*s*t)
    return o.reshape(Gh,ss,Gw,ss).mean((1,3))
V=2628/1900
ROI=dict(shinovar_west=[(338,362),(390,362),(388,440),(378,520),(388,600),(398,672),(355,672),(306,560),(318,450)],
misted=[(423,400),(480,405),(560,455),(620,515),(700,553),(775,590),(768,628),(690,618),(640,600),(592,605),(562,655),(500,708),(445,705),(450,650),(495,600),(503,540),(480,470),(440,440)],
urithiru=[(770,600),(850,585),(960,645),(1030,620),(1100,620),(1185,655),(1192,705),(1120,712),(1000,708),(938,722),(930,762),(888,790),(850,798),(815,755),(828,690),(828,650)],
horneater=[(1240,445),(1290,450),(1298,505),(1272,655),(1262,678),(1216,678),(1220,600),(1238,540)],
kholinar=[(1298,575),(1350,535),(1480,535),(1492,600),(1420,612),(1310,628)],
unclaimed=[(1490,625),(1600,540),(1690,462),(1712,480),(1722,505),(1726,600),(1700,640),(1672,700),(1655,735),(1590,752),(1520,752),(1500,720),(1505,650)],
iri=[(580,228),(630,216),(635,250),(560,305),(495,300),(525,250)],
rira=[(625,330),(700,287),(738,283),(752,312),(700,345),(650,380)],
thaylenah=[(1135,945),(1200,922),(1285,962),(1200,966),(1135,962)])
im=np.asarray(Image.open(R).convert('RGB')).astype(float)
L=im.mean(-1); gold=((im[...,0]-im[...,2]>85)&(im[...,0]>150))
hp=L-blur(L,4); hp[gold]=0
wt=1-gold.astype(float)
loc=np.sqrt(blur(hp*hp,5)/np.maximum(blur(wt,5),.2))
s=((im.max(-1)-im.min(-1))/(im.max(-1)+1)); grey=np.clip((.62-blur(s*wt,4)/np.maximum(blur(wt,4),.2))/.3,0,1)
sig=np.clip((loc-9)/9,0,1)*(.35+.65*grey)
glyph=np.zeros((Gh,Gw))
S=warp(sig,inv)
for n,poly in ROI.items():
    m=Image.new('L',(im.shape[1],im.shape[0]));ImageDraw.Draw(m).polygon([(x*V,y*V) for x,y in poly],fill=1)
    w=warp(np.asarray(m).astype(float),inv); glyph=np.maximum(glyph,S*w)
# close label holes: smooth, threshold softly
f=blur(glyph,3); mask=np.clip((f-.36)/.36,0,1)
res=np.hypot(*(np.c_[p,np.ones(len(p))]@A-q).T);print('registration residual: rms %.1f km, max %.1f km over %d points'%((res**2).mean()**.5,res.max(),len(p)))
# --- Coasts of both maps ----------------------------------------------------------------------
# Both maps draw the same coast. Each is classified into sea and land on a 1.28 km grid, and the
# coloured map is nudged onto the endpaper by local block matching.
CW,CH,CC=4096,2458,1.28
ends_px,ends_km=np.array(ee),np.array([km(v) for v in ee])
AE=np.linalg.lstsq(np.c_[ends_px,np.ones(len(ee))],ends_km,rcond=None)[0];invE=np.linalg.inv(np.vstack([AE.T,[0,0,1]]))
def fblur(a,r,n=2):
    a=a.astype(np.float32)
    for _ in range(n):
        for ax in(0,1):
            k=2*r+1;pd=[(0,0)]*2;pd[ax]=(r+1,r);c=np.cumsum(np.pad(a,pd,mode='edge'),axis=ax,dtype=np.float64)
            a=((np.take(c,range(k,c.shape[ax]),ax)-np.take(c,range(0,c.shape[ax]-k),ax))/k).astype(np.float32)
    return a
grow=lambda m,r:fblur(m,r,1)>1e-4
CX,CY=np.meshgrid(np.arange(CW,dtype=np.float32)*CC,np.arange(CH,dtype=np.float32)*CC)
def look(path,M,dx=0,dy=0):  # row 0 = south
    img=np.asarray(Image.open(path).convert('RGB')).astype(np.float32);X,Y=CX+dx,CY+dy
    u=np.clip(M[0,0]*X+M[0,1]*Y+M[0,2]-.5,0,img.shape[1]-1.01);v=np.clip(M[1,0]*X+M[1,1]*Y+M[1,2]-.5,0,img.shape[0]-1.01)
    i,j=u.astype(int),v.astype(int);s,t=(u-i)[...,None],(v-j)[...,None]
    return (img[j,i]*(1-s)*(1-t)+img[j,i+1]*s*(1-t)+img[j+1,i]*(1-s)*t+img[j+1,i+1]*s*t).astype(np.float32)
def letters(G,dark):
    r_,g_,b_=G[...,0],G[...,1],G[...,2];o=(r_>b_+45)&(r_>g_+14)&(r_>120);o&=fblur(o,2,1)>.2
    return grow(o,2)|(grow(o,5)&(G.mean(-1)<dark))
sea=lambda G,t,w:np.clip((G[...,2]-(G[...,0]+G[...,1])/2-t)/w,-1,1)
EG=look(E,invE);se,ue=sea(EG,27,12),letters(EG,85)
ellipse=((CX-2620)/2560)**2+((CY-1573)/1480)**2
usable=(ellipse<.97)&(np.hypot(CX-1120,CY-420)>230);ue|=~usable
def halve(a): return a[:CH//2*2,:CW//2*2].reshape(CH//2,2,CW//2,2).mean((1,3))
def match(G):
    a=halve(np.where(letters(G,80),0,sea(G,36,14)));b_=halve(np.where(ue,0,se));o=[]
    for cy in range(100,CH//2-50,100):
        for cx in range(50,CW//2,100):
            if ellipse[2*cy,2*cx]>.85: continue
            y0,y1,x0,x1=max(cy-70,8),min(cy+70,CH//2-8),max(cx-70,8),min(cx+70,CW//2-8);B_=b_[y0:y1,x0:x1];A_=a[y0:y1,x0:x1]
            if min((A_<0).mean(),(A_>0).mean(),(B_<0).mean(),(B_>0).mean())<.06: continue
            v,dx,dy=max(((a[y0+j:y1+j,x0+i:x1+i]*B_).mean(),i,j) for i in range(-7,8) for j in range(-7,8))
            if v>.55 and max(abs(dx),abs(dy))<7: o.append((cx*2*CC,cy*2*CC,dx*2*CC,dy*2*CC,v))
    return np.array(o)
RG=look(R,inv);mt=match(RG)
print('coast match before: %d tiles, median offset %.1f km, 90%% %.1f km'%(len(mt),np.median(np.hypot(mt[:,2],mt[:,3])),np.percentile(np.hypot(mt[:,2],mt[:,3]),90)))
def nudge(x,y):
    """Offset (km) to add to a world position before looking it up in the coloured map."""
    x,y=np.asarray(x,float),np.asarray(y,float);n=np.zeros(x.shape+(2,));d=np.full(x.shape,1e-9)
    for a,b_,u,v,w in mt:
        k=w*np.exp(-((x-a)**2+(y-b_)**2)/(2*240.**2));d+=k;n[...,0]+=k*u;n[...,1]+=k*v
    return n/d[...,None]
# --- Output ----------------------------------------------------------------------------------
gx,gy=np.meshgrid((np.arange(1280)+.5)*cell,(np.arange(768)+.5)*cell);o=nudge(gx,gy)/cell
u=np.clip(gx/cell-.5+o[...,0],0,1278.9);v=np.clip(gy/cell-.5+o[...,1],0,766.9);i,j=u.astype(int),v.astype(int);s,t=u-i,v-j
m=mask[::-1];m=m[j,i]*(1-s)*(1-t)+m[j,i+1]*s*(1-t)+m[j+1,i]*(1-s)*t+m[j+1,i+1]*s*t
for rs in parts(m<.5):  # labels punch holes into the drawing
    if sum(b_-a for _,a,b_ in rs)<900: paint(m,rs,.8)
m=m.reshape(384,2,640,2).mean((1,3));v=np.round(np.clip(m,0,1)*63).astype('uint8')
d=b'RSHM'+struct.pack('<HH',640,384)+zlib.compress(v.tobytes(),9)[2:-4];open('world/terrain/mountains.bin','wb').write(d);print('mask bytes',len(d))
