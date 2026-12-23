"""Trace the mountain mask and river lines from the official Roshar map into world/terrain/.

Run from the repository root (needs numpy, Pillow and the git-ignored illustrations/):

    python3 tools/trace-map/trace.py

Writes coast.bin, mountains.bin and rivers.toml there. The coloured Rhythm of War map is
registered to the endpaper map, which defines the world frame, with an affine fit over city dots.
The regions of interest below only keep coastlines and labels out; outlines come from the drawing.
"""
import heapq, struct, zlib
import numpy as np
from PIL import Image, ImageDraw, ImageFilter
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
im=np.asarray(Image.open(R).convert('RGB').filter(ImageFilter.GaussianBlur(.8))).astype(float)
r,g,b=im[...,0],im[...,1],im[...,2]
F=dict(ne=(1420,440,1000/1800),se=(1420,860,1000/1800),mid=(620,560,1000/1800),shin=(440,480,1/3))
from numpy.lib.stride_tricks import sliding_window_view as sw
teal=np.minimum(g,b)-r
def box(a,k): return sw(np.pad(a,k,mode='edge'),(2*k+1,2*k+1)).mean((2,3))
score=teal-box(teal,9)            # locally more teal than surroundings
water=(b>150)&(r<110)
cost=1/(0.06+np.clip(score/45,0,1.2)); cost[water]=2.5
RV=[ # name, frame, mouth -> source, parent index optional
('Bayla','ne',[(90,235),(60,330),(90,380),(140,390),(150,440),(145,505)]),
('Northgrip','ne',[(605,55),(615,130),(620,225),(690,250),(700,315)]),
('Herdazian','ne',[(850,100),(835,150),(805,205),(835,250),(870,265),(850,380),(800,500),(800,565)]),
('Windrunner','ne',[(1150,125),(1135,260),(1105,310),(1130,350),(1215,440),(1290,490),(1385,510),(1390,560)]),
('Windrunner west fork','ne',[(1105,310),(1040,310),(950,310)]),
('Revolar','ne',[(1130,350),(1085,405),(1040,430),(1005,475),(970,550),(940,580)]),
('Kholinar','ne',[(1215,450),(1190,490),(1190,540),(1187,645)]),
('Kholinar west fork','ne',[(1180,528),(1130,550),(1120,585)]),
('Dumadari','ne',[(560,1057),(615,980),(630,930),(620,870),(690,820),(720,770)]),
('Dumadari east','ne',[(560,1057),(650,1040),(690,1000),(765,980)]),
('Veden','ne',[(395,1030),(410,970),(480,905),(500,880)]),
('Deathbend','ne',[(640,1135),(740,1137),(800,1163),(830,1148),(910,1105),(1000,1105),(1100,1080),(1200,1110),(1240,1110),(1300,1078)]),
('Alethkar central','ne',[(740,1137),(765,1110),(820,1060),(830,960),(855,870),(860,825)]),
('Alethkar lake outflow','ne',[(860,1118),(885,1080),(912,1045)]),
('Lake inflow west','ne',[(1070,895),(1075,865),(1010,820),(960,790),(960,768)]),
('Lake inflow Rathalas','ne',[(1075,865),(1110,800),(1095,760)]),
('Deathbend north fork','ne',[(1005,1105),(1080,1030),(1140,970)]),
('Deathbend hills fork','ne',[(1110,1078),(1150,1050),(1225,970),(1290,935)]),
('Deathbend south fork','ne',[(1100,1080),(1083,1125),(1120,1190)]),
('Frostlands east','se',[(815,405),(825,480),(910,490),(925,525),(1000,530),(1045,525)]),
('Frostlands west','se',[(580,415),(615,475),(700,490),(765,490)]),
('Frostlands south','se',[(838,772),(900,770),(950,785)]),
('Varikev','ne',[(1450,215),(1420,270),(1410,300)]),
('Azish Imperial','mid',[(580,940),(650,870),(670,850),(720,845),(770,790),(780,765),(840,740)]),
('Emuli','mid',[(575,985),(640,975),(740,1005),(790,980),(840,965)]),
('Tukari','mid',[(865,1110),(860,1060),(920,990),(905,950)]),
('Purelake Bayla feeder','mid',[(1215,385),(1240,430),(1235,480),(1270,530)]),
('Purelake Yulay feeder','mid',[(692,335),(657,350),(650,390)]),
('Alm','shin',[(840,1555),(890,1465),(940,1380),(960,1345)]),
('Liafor','mid',[(60,892),(180,870),(270,845),(310,850)]),
('Shin north','shin',[(335,525),(415,635),(490,625),(545,665),(620,730),(670,765)]),
('Shin north fork','shin',[(545,665),(600,655),(655,650)]),
('Shin northeast','shin',[(425,460),(490,530),(555,537)]),
('Shin central','shin',[(390,1160),(400,1080),(430,990),(490,930),(560,920),(690,875)]),
('Shin south','shin',[(480,1245),(520,1180),(485,1110),(540,1100),(600,1045),(655,1045)])]
def path(a,c):
    (ax,ay),(cx,cy)=a,c;m=22;x0,x1=min(ax,cx)-m,max(ax,cx)+m+1;y0,y1=min(ay,cy)-m,max(ay,cy)+m+1
    C=cost[y0:y1,x0:x1];h,w=C.shape;D=np.full((h,w),1e18);P={};s=(ay-y0,ax-x0);t=(cy-y0,cx-x0);D[s]=0;q=[(0,s)]
    while q:
        d,u=heapq.heappop(q)
        if u==t:break
        if d>D[u]:continue
        for i in(-1,0,1):
            for j in(-1,0,1):
                v=(u[0]+i,u[1]+j)
                if (i or j) and 0<=v[0]<h and 0<=v[1]<w:
                    n=d+C[v]*(i*i+j*j)**.5
                    if n<D[v]:D[v]=n;P[v]=u;heapq.heappush(q,(n,v))
    o=[t]
    while o[-1]!=s:o.append(P[o[-1]])
    return [(x+x0,y+y0) for y,x in o[::-1]]
def snap(p,rad=5):
    x,y=p;w=score[y-rad:y+rad+1,x-rad:x+rad+1];j=np.unravel_index(w.argmax(),w.shape);return (x-rad+j[1],y-rad+j[0]) if w.max()>12 else p
def rdp(p,e):
    if len(p)<3:return p
    a,b=p[0],p[-1];d=b-a;n=np.hypot(*d)+1e-9;h=np.abs(d[0]*(p[:,1]-a[1])-d[1]*(p[:,0]-a[0]))/n;k=h.argmax()
    return np.r_[rdp(p[:k+1],e)[:-1],rdp(p[k:],e)] if h[k]>e else p[[0,-1]]
res=np.hypot(*(np.c_[p,np.ones(len(p))]@A-q).T);print('registration residual: rms %.1f km, max %.1f km over %d points'%((res**2).mean()**.5,res.max(),len(p)))
out=[];cov=[]
ends={}
for n,f,wp in RV:
    ox,oy,s=F[f];px=[snap((round(ox+x*s),round(oy+y*s))) for x,y in wp]
    # tributaries start exactly on the parent path
    if n in('Windrunner west fork','Revolar','Kholinar','Kholinar west fork','Alethkar central','Alethkar lake outflow','Lake inflow Rathalas','Deathbend north fork','Deathbend hills fork','Deathbend south fork','Frostlands east','Shin north fork'):
        al=np.concatenate(list(ends.values()));px[0]=tuple(int(v) for v in al[((al-np.array(px[0]))**2).sum(1).argmin()])
    P=[px[0]]
    for a,c in zip(px,px[1:]):P+=path(a,c)[1:]
    P=np.array(P);ends[n]=P;cov.append((score[P[:,1],P[:,0]]>8).mean())
    sm=P.astype(float).copy();
    for _ in range(3): sm[1:-1]=(sm[:-2]+2*sm[1:-1]+sm[2:])/4
    k=np.c_[sm+.5,np.ones(len(sm))]@A;k=rdp(k,1.2);out.append((n,k))
    print(f'{n:24s} {len(k):3d} pts {np.hypot(*np.diff(k,axis=0).T).sum():6.0f} km  on-ink {cov[-1]:.2f}')
# --- Coastline -------------------------------------------------------------------------------
# Both maps draw the same coast. Each is classified into sea and land on a 1.28 km grid, the coloured
# map is nudged onto the endpaper by local block matching, and the two scores are combined so that
# labels, sand banks, wave lines and meridian lines of one map are settled by the other.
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
# Labels standing in open water (km); no land is drawn inside these outlines.
SEA_LABELS=[[(2010,2520),(2010,2690),(2500,2720),(2500,2590)],[(2760,2540),(2760,2680),(2860,2680),(3190,2590),(3190,2470),(3000,2490)],[(2180,2050),(2180,2160),(2540,2230),(2540,2130)],
[(2750,2190),(2750,2300),(2960,2350),(2960,2250)],[(1990,2985),(1990,3130),(3200,3130),(3200,2985)],[(1990,150),(1990,290),(3130,290),(3130,150)],[(3700,2935),(4250,2745),(4640,2520),(4640,2380),(4200,2620),(3700,2810)],
[(380,2050),(380,2200),(1060,2830),(1120,2740),(480,2060)],[(530,1700),(640,1700),(720,1470),(890,1220),(890,1130),(800,1130),(640,1330)],[(1990,1640),(1990,1770),(2300,1740),(2560,1750),(2560,1660),(2250,1640)],
[(2930,870),(2930,950),(3440,1045),(3450,1000),(3450,985),(3335,955),(3100,915)],[(2760,640),(2760,740),(3080,665),(3300,640),(3300,575),(3180,578)],[(3410,570),(3430,610),(3560,560),(3720,480),(3735,455),(3690,430)],[(4860,1190),(4860,1335),(4965,1335),(4965,1190)],
[(4915,770),(4915,825),(5040,825),(5040,770)],[(1112,744),(1112,805),(1318,805),(1318,749),(1190,744)],[(2150,2290),(2150,2322),(2285,2342),(2330,2352),(2330,2290)],[(0,100),(0,470),(900,470),(900,100)]]
wide=Image.new('L',(CW,CH));dr=ImageDraw.Draw(wide)
for q in SEA_LABELS: dr.polygon([(x/CC,y/CC) for x,y in q],fill=1)
wide=np.asarray(wide)>0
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
cg=nudge(*np.meshgrid(np.arange(0,5250,40.),np.arange(0,3160,40.)))
def full(f):
    u=np.clip(CX/40,0,f.shape[1]-1.01);v=np.clip(CY/40,0,f.shape[0]-1.01);i,j=u.astype(int),v.astype(int);s,t=u-i,v-j
    return (f[j,i]*(1-s)*(1-t)+f[j,i+1]*s*(1-t)+f[j+1,i]*(1-s)*t+f[j+1,i+1]*s*t).astype(np.float32)
RG=look(R,inv,full(cg[...,0]),full(cg[...,1]));m2=match(RG)
print('coast match after:  %d tiles, median offset %.1f km, 90%% %.1f km'%(len(m2),np.median(np.hypot(m2[:,2],m2[:,3])),np.percentile(np.hypot(m2[:,2],m2[:,3]),90)))
sr,ur=sea(RG,36,14),letters(RG,80)
wR,wE=(~ur)*1.,(~ue)*1.6
val=np.where(wR+wE>0,(wR*sr+wE*se)/np.maximum(wR+wE,1e-6),0).astype(np.float32)
# Clear blue on the coloured map settles thin wave and meridian lines of the endpaper.
# Thaylenah is painted blue-grey there, so the endpaper decides alone.
thaylen=((CX>3010)&(CX<3695)&(CY>300)&(CY<620))|((CX>2800)&(CX<2935)&(CY>480)&(CY<600))
val[(~ur)&(sr>.95)&~thaylen]=1
wide|=CX<20;have=wR+wE>0;val[wide]=1;have|=wide
for rad in(1,2,3,5,8,12,20,40):
    n_,d_=fblur(np.where(have,val,0),rad),fblur(have,rad);new=~have&(d_>.12);val[new]=(n_/np.maximum(d_,1e-6))[new];have|=new
wet=fblur(val,1,1)>0
def parts(m):
    """8-connected parts as (label per run, runs)."""
    runs=[];par=[];prev=[]
    def find(a):
        while par[a]!=a: par[a]=par[par[a]];a=par[a]
        return a
    for y in range(m.shape[0]):
        d=np.diff(np.r_[0,m[y].astype(np.int8),0]);cur=[];k=0
        for a,b_ in zip(np.flatnonzero(d>0),np.flatnonzero(d<0)):
            i=len(runs);runs.append((y,a,b_));par.append(i);cur.append(i)
            while k<len(prev) and runs[prev[k]][2]<a: k+=1
            q=k
            while q<len(prev) and runs[prev[q]][1]<=b_: par[find(prev[q])]=find(i);q+=1
        prev=cur
    g={}
    for i,rn in enumerate(runs): g.setdefault(find(i),[]).append(rn)
    return list(g.values())
def paint(m,rs,v):
    for y,a,b_ in rs: m[y,a:b_]=v
# Drawn rivers are blue too: along their lines only water wide enough to be a bay stays water.
line=Image.new('L',(CW,CH));dr=ImageDraw.Draw(line)
for n,k in out:
    k-=nudge(k[:,0],k[:,1]);dr.line([(x/CC,y/CC) for x,y in k],fill=1,width=9)
broad=grow(fblur(wet,3,1)>.999,3)
wet&=broad|~(np.asarray(line)>0)
at=lambda x,y,rs:any(yy==int(y/CC) and a<=x/CC<b_ for yy,a,b_ in rs)
kind=np.zeros((CH,CW),np.uint8)
for rs in parts(wet):
    size=sum(b_-a for _,a,b_ in rs)
    if at(2300,1690,rs): paint(kind,rs,2)
    elif size>200000: paint(kind,rs,1)
    elif size>1500: paint(kind,rs,3);print('lake at',np.mean([(a+b_)/2*CC for _,a,b_ in rs]).round(),np.mean([y*CC for y,_,_ in rs]).round(),'km, %d km2'%(size*CC*CC))
isl=0;lost=0
for rs in parts(kind==0):
    size=sum(b_-a for _,a,b_ in rs)
    if size<5: paint(kind,rs,1);lost+=1
    else: isl+=1
print('land parts kept %d, specks dropped %d'%(isl,lost))
wet=kind>0
# Signed distance to the shore, positive on land, clamped to 7 steps of 0.8 km.
sd=np.full((CH,CW),6.4,np.float32);sw_=sd.copy()
for j in range(-5,6):
    for i in range(-5,6):
        d=np.hypot(i,j)*CC
        if 0<d<6.5: s_=np.roll(wet,(j,i),(0,1));sd[s_]=np.minimum(sd[s_],d);sw_[~s_]=np.minimum(sw_[~s_],d)
sd=fblur(np.where(wet,-(sw_-CC/2),sd-CC/2),1,1)[::2,::2]
q=np.clip(np.round(sd/.8),-7,7).astype(int);q[(q==0)&(sd>0)]=1
kn=kind[::2,::2];lake=np.zeros(kn.shape,np.uint8)
for v in(2,3): lake[grow(kind==v,2)[::2,::2]]=v
b=((q+8)|(lake<<4)).astype(np.uint8)
d=b'RSHC'+struct.pack('<HHf',b.shape[1],b.shape[0],CC*2000)+zlib.compress(b.tobytes(),9)[2:-4];open('world/terrain/coast.bin','wb').write(d)
print('coast bytes',len(d),'land nodes',(q>0).sum())

# --- Output ----------------------------------------------------------------------------------
with open('world/terrain/rivers.toml','w') as h:
    h.write('# Centre lines of the rivers drawn on the official Roshar map, traced by us and registered to the\n# endpaper-map world frame (29 city control points, 1.7 km rms). Mouth first; kilometres (x east, y north).\n')
    for n,k in out:h.write(f'\n[[rivers]]\nname = "{n}"\npoints_km = [{", ".join(f"[{x:.1f}, {y:.1f}]" for x,y in k)}]\n')
gx,gy=np.meshgrid((np.arange(1280)+.5)*cell,(np.arange(768)+.5)*cell);o=nudge(gx,gy)/cell
u=np.clip(gx/cell-.5+o[...,0],0,1278.9);v=np.clip(gy/cell-.5+o[...,1],0,766.9);i,j=u.astype(int),v.astype(int);s,t=u-i,v-j
m=mask[::-1];m=m[j,i]*(1-s)*(1-t)+m[j,i+1]*s*(1-t)+m[j+1,i]*(1-s)*t+m[j+1,i+1]*s*t
for rs in parts(m<.5):  # labels punch holes into the drawing
    if sum(b_-a for _,a,b_ in rs)<900: paint(m,rs,.8)
m=m.reshape(384,2,640,2).mean((1,3));v=np.round(np.clip(m,0,1)*63).astype('uint8')
d=b'RSHM'+struct.pack('<HH',640,384)+zlib.compress(v.tobytes(),9)[2:-4];open('world/terrain/mountains.bin','wb').write(d);print('mask bytes',len(d))
