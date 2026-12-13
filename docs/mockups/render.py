#!/usr/bin/env python3
"""Render BigThoughts design plates using the app's Lucide geometry and rsvg-convert."""
import html
import json
import re
import subprocess
from functools import lru_cache
from pathlib import Path

HERE = Path(__file__).resolve().parent
ICONS = json.loads((HERE.parents[1] / 'assets/lucide.json').read_text())
ILLUSTRATION = HERE.parent / 'examples/estuary.media/estuary-section.svg'
W, H = 1440, 900
FONT = 'Adwaita Sans, Liberation Sans, sans-serif'

LIGHT = dict(chrome='#f6f5ef', panel='#fbfaf6', bg='#f4f2e9', dot='#c9c8bc', ink='#242d29', mute='#59645d', low='#6c766e', line='#d8dbd1', hover='#e8ede4', white='#fffdf7', accent='#315e52', root='#e7eee3', rootline='#9eb6a5', row='#f1f1ea', blue='#386a8c')
DARK = dict(chrome='#232c2b', panel='#202928', bg='#192120', dot='#485651', ink='#e4ede5', mute='#b4c0b7', low='#94a299', line='#3b4a45', hover='#2e423d', white='#273531', accent='#a5d4be', root='#2f433c', rootline='#688a7c', row='#283633', blue='#9abbde')
PALETTES = [
    ('#a36e47','#efe0d1','#664324','#bc956d','#46372a'),
    ('#726c91','#e8e4ee','#524a73','#a79bc4','#3a3349'),
    ('#637e68','#e1e9dc','#3d604b','#91b69a','#314338'),
    ('#4e817c','#dcebe4','#305f55','#87b7aa','#263f3a'),
    ('#547c9e','#deebf2','#365a7a','#8cb3cf','#293f51'),
    ('#a67663','#f1e3db','#754e3c','#c59b87','#46352e'),
]
BRANCHES = [
    (-1,112,'Habitat','leaf',['Salt marsh','Mudflat margin','Reed beds']),
    (-1,310,'Permits','stamp',['Water consent','Site access']),
    (-1,510,'Delivery','calendar-days',['Phase 1','Low-tide window','Materials']),
    (+1,112,'Fieldwork','footprints',['Transects','Sediment cores','Photo stations']),
    (+1,310,'Monitoring','activity',['Weekly surveys','Water level','Species log']),
    (+1,510,'Reporting','clipboard-list',['Baseline','Review notes']),
]

def esc(s): return html.escape(str(s), quote=True)

class Plate:
    def __init__(self, dark=False):
        self.p = DARK if dark else LIGHT
        self.dark = dark
        self.a = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}">']
    def add(self, s): self.a.append(s)
    def rect(self,x,y,w,h,fill,r=0,stroke='none',sw=1): self.add(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" fill="{fill}" stroke="{stroke}" stroke-width="{sw}"/>')
    def line(self,x,y,X,Y,stroke=None,sw=1): self.add(f'<path d="M{x} {y}L{X} {Y}" stroke="{stroke or self.p["line"]}" stroke-width="{sw}"/>')
    def path(self,d,stroke='none',sw=1,fill='none',dash=''):
        self.add(f'<path d="{d}" fill="{fill}" stroke="{stroke}" stroke-width="{sw}" stroke-linecap="round" stroke-linejoin="round" {f"stroke-dasharray={chr(34)}{dash}{chr(34)}" if dash else ""}/>')
    def circ(self,x,y,r,fill,stroke='none',sw=1): self.add(f'<circle cx="{x}" cy="{y}" r="{r}" fill="{fill}" stroke="{stroke}" stroke-width="{sw}"/>')
    def txt(self,x,y,s,size=13,fill=None,weight=400,anchor='start',spacing=0,family=FONT):
        self.add(f'<text x="{x}" y="{y}" text-anchor="{anchor}" font-family="{family}" font-size="{size}" font-weight="{weight}" fill="{fill or self.p["ink"]}" letter-spacing="{spacing}">{esc(s)}</text>')
    def icon(self,name,x,y,s=19,color=None,sw=1.65):
        self.add(f'<g transform="translate({x} {y}) scale({s/24})" fill="none" stroke="{color or self.p["mute"]}" stroke-width="{sw}" stroke-linecap="round" stroke-linejoin="round">{iconpaths(name)}</g>')
    def finish(self,name):
        self.add('</svg>')
        svg=HERE/(name+'.svg'); svg.write_text('\n'.join(self.a)+'\n')
        subprocess.run(['rsvg-convert','-o',str(svg.with_suffix('.png')),str(svg)],check=True)

@lru_cache(maxsize=None)
def iconpaths(name):
    parts=ICONS[name]
    return ''.join('<'+tag+''.join(f' {k}="{esc(v)}"' for k,v in attrs.items())+'/>' for tag,attrs in parts)


def chrome(q, mode):
    p=q.p
    q.rect(0,0,W,H,p['bg']); q.rect(0,0,W,111,p['chrome'])
    q.icon('git-branch',18,12,17,p['accent']); q.txt(42,26,'BigThoughts',14,weight=700)
    q.txt(720,26,'estuary.md',13,p['mute'],500,'middle')
    for x,ic in [(1335,'minus'),(1371,'square'),(1407,'x')]: q.icon(ic,x,13,15,p['low'])
    q.line(0,40,W,40)
    for x,t in [(18,'File'),(60,'Edit'),(105,'Topic'),(160,'Format'),(225,'View'),(276,'Help')]: q.txt(x,58,t,12.5)
    q.line(0,68,W,68)
    tools=[(20,'folder-open'),(60,'undo-2'),(90,'redo-2'),(140,'corner-down-right'),(174,'list-plus'),(208,'share-2'),(242,'link'),(276,'message-square'),(328,'paintbrush'),(362,'shapes'),(396,'image'),(452,'search'),(486,'filter')]
    for x,ic in tools:
        if (mode=='style' and ic=='paintbrush') or (mode=='library' and ic=='shapes'): q.rect(x-6,75,30,29,p['hover'],5)
        q.icon(ic,x,80,19)
    for x in [49,126,314,438]: q.line(x,80,x,99)
    for x,ic in [(1300,'scan'),(1335,'list-tree'),(1370,'columns-2'),(1405,'panel-right')]:
        if ic=='panel-right' and mode: q.rect(x-6,75,30,29,p['hover'],5)
        q.icon(ic,x,80,19)
    q.line(0,111,W,111)
    q.rect(0,861,W,39,p['chrome']); q.line(0,861,W,861)
    q.icon('minus',16,873,15); q.txt(42,885,'100%' if not mode else '84%',12,weight=600)
    q.icon('plus',88,873,15); q.line(116,872,116,889)
    q.icon('scan',129,872,17); q.txt(159,885,'Fit',12,p['mute']); q.line(198,872,198,889)
    q.icon('focus',211,872,17); q.txt(237,885,'Focus',12,p['mute'])
    q.txt(720,885,'23 topics  /  1 relationship',12,p['low'],anchor='middle')
    q.circ(1349,880,3,p['accent']); q.txt(1360,885,'Saved',12,p['mute']); q.icon('chevron-up',1411,872,16)


def canvas(q,side=False,select=None):
    p=q.p; cw=1110 if side else W
    q.add(f'<defs><pattern id="paper-grid" width="13" height="13" patternUnits="userSpaceOnUse"><circle cx=".8" cy=".8" r=".66" fill="{p["dot"]}" opacity=".62"/></pattern><clipPath id="canvas-clip"><rect x="0" y="112" width="{cw}" height="748"/></clipPath></defs>')
    q.rect(0,112,cw,748,'url(#paper-grid)'); q.add('<g clip-path="url(#canvas-clip)">')
    scale=.84 if side else 1
    q.add(f'<g transform="translate({(cw-1230*scale)/2} {225 if side else 172}) scale({scale})">')
    # Independent cross-link: attachment/content overlap is avoided by rendering this behind topics.
    cross='#8a9bab' if q.dark else '#7f909e'
    q.path('M865 330 C933 356 919 418 969 468',cross,1.6,dash='5 5')
    q.path('M961 467 L970 469 L968 461',cross,1.6)
    q.rect(911,397,61,21,p['bg'],3); q.txt(941,412,'feeds',11,p['mute'],500,'middle')
    for palette,(side,y,label,icon,children) in zip(PALETTES,BRANCHES):
        line,fill,ink=palette[:3] if not q.dark else (palette[3],palette[4],palette[3])
        root=515 if side<0 else 701; lead=347 if side<0 else 874; tail=lead+side*66
        q.path(f'M{root} 304 C{root+side*77} 304 {lead-side*68} {y-4} {lead} {y-2} L{lead} {y+2} C{lead-side*68} {y+4} {root+side*77} 312 {root} 312Z',fill=line)
        q.line(lead,y,tail+side*9,y,line,1.55)
        for j,child in enumerate(children):
            ly=y+(j-(len(children)-1)/2)*47
            edge=253 if side<0 else 971
            q.path(f'M{tail} {y} C{tail+side*31} {y} {edge-side*21} {ly} {edge} {ly}',line,1.55)
            x=(113 if side<0 else edge); w=140 if side<0 else 149
            # Plain leaf labels on a ruled baseline; preserve white space rather than making every node a card.
            q.line(x,ly,x+w,ly,line,1.1)
            q.txt(x+(w-8 if side<0 else 8),ly-8,child,15,p['ink'],500,'end' if side<0 else 'start')
            if child=='Weekly surveys':
                q.icon('square-check',1096,ly-24,15,line)
            if child=='Review notes':
                q.icon('paperclip',1077,ly-24,15,line)
                q.icon('notebook-pen',1096,ly-24,15,line)
        q.rect(lead-65,y-21,130,42,fill,8)
        q.icon(icon,lead-52,y-9,18,ink)
        q.txt(lead-27,y+5,label,15,ink,650)
        q.circ(tail+side*6,y,5.4,p['bg'],line,1.2)
        q.line(tail+side*6-2.3,y,tail+side*6+2.3,y,line,1.1)
        if select==label:
            q.rect(lead-70,y-26,140,52,'none',10,p['blue'],1.6)
            q.rect(lead+67,y+23,6,6,p['white'],1,p['blue'],1.2)
    q.rect(514,240,188,136,p['root'],17,p['rootline'],1.2)
    inner=re.sub(r'^\s*<svg[^>]+>|</svg>\s*$', '', ILLUSTRATION.read_text()).strip()
    q.add(f'<g transform="translate(550 253) scale(.98)" fill="none">{inner}</g>')
    q.txt(608,329,'Estuary',24,p['ink'],700,'middle')
    q.txt(608,354,'restoration',24,p['ink'],700,'middle')
    q.add('</g></g>')


def panel(q, name, ic):
    p=q.p; q.rect(1110,112,330,749,p['panel']); q.line(1110,111,1110,861)
    q.icon(ic,1128,127,18,p['accent']); q.txt(1155,142,name,15,weight=700); q.icon('x',1401,128,15,p['mute'])
    q.line(1110,158,1440,158)

def field(q,y,label,value,ic=None,dropdown=True):
    p=q.p
    q.txt(1132,y+19,label,13,p['mute'])
    q.rect(1252,y,164,29,p['white'],4,p['line'])
    x=1263
    if ic: q.icon(ic,x,y+7,15); x+=23
    q.txt(x,y+19,value,12.5,weight=500)
    if dropdown: q.icon('chevron-down',1394,y+8,14,p['low'])

def section(q,y,name):
    q.txt(1132,y,name,11,q.p['low'],700,spacing=1.2)


def inspector(q):
    p=q.p; panel(q,'Style','paintbrush'); q.rect(1130,173,290,31,p['row'],5)
    for x,t in [(1177,'Map'),(1273,'Levels'),(1370,'Rules')]:
        if t=='Map': q.rect(1132,175,91,27,p['white'],4,p['line'])
        q.txt(x,193,t,12,p['ink'] if t=='Map' else p['mute'],650 if t=='Map' else 500,'middle')
    section(q,232,'ARRANGEMENT'); field(q,244,'Layout','Horizontal','git-fork'); field(q,281,'Auto align','Full'); field(q,318,'Density','Standard')
    for x,t,c in [(1132,'Balanced',True),(1272,'Align levels',False)]:
        q.rect(x,365,15,15,p['accent'] if c else p['white'],3,p['accent'] if c else p['line']);
        if c:q.icon('check',x+2,367,11,p['white'],2.2)
        q.txt(x+22,377,t,12,p['mute'])
    q.line(1132,399,1417,399); section(q,424,'CONNECTORS'); field(q,436,'First level','Tapered curve'); field(q,473,'Deeper levels','S-bend'); field(q,510,'Width','1.5 px',dropdown=False)
    q.line(1132,558,1417,558); section(q,584,'PALETTE'); field(q,598,'Color mode','Branch'); q.txt(1132,656,'Branch colors',13,p['mute'])
    for i,pal in enumerate(PALETTES): q.rect(1254+i*26,641,21,21,pal[0],4)
    q.txt(1132,696,'Canvas',13,p['mute']); q.rect(1254,679,162,27,p['white'],4,p['line']); q.rect(1261,685,15,15,p['bg'],3,p['line']); q.txt(1284,697,'#F4F2E9',12.5); q.icon('chevron-down',1395,686,14)
    q.line(1132,724,1417,724); section(q,749,'SELECTION'); q.icon('activity',1133,762,16,p['accent']); q.txt(1157,775,'Monitoring',13,weight=600)
    q.rect(1132,809,118,30,p['white'],4,p['line']); q.txt(1191,828,'Save preset…',12,p['mute'],600,'middle')
    q.rect(1261,809,155,30,p['white'],4,p['line']); q.txt(1338,828,'Reset map overrides',12,p['mute'],500,'middle')


def gallery(q):
    p=q.p; panel(q,'Vectors','shapes'); q.rect(1130,174,290,32,p['row'],5,p['line']); q.icon('search',1141,182,16); q.txt(1166,195,'Search vectors',12,p['low'])
    q.rect(1130,219,290,31,p['row'],5)
    for x,t in [(1178,'All'),(1273,'Lucide'),(1370,'Imported')]:
        if t=='All': q.rect(1132,221,91,27,p['hover'],4)
        q.txt(x,239,t,12,p['ink'] if t=='All' else p['mute'],650 if t=='All' else 500,'middle')
    section(q,280,'IMPORTED')
    imported=[('Reed beds','#bfcc98','M3 25h24M8 23V5m0 12-4-3m4 0 4-4m3 13V2m0 15 4-3m2 9V8m0 9 5-4'),('Survey pin','#b3c9df','M15 2v5m0 16v5M2 15h5m16 0h5M15 7l7 8-7 8-7-8zM13 15h4'),('Tidal basin','#a7d8cc','M2 12h4l6 8h7l6-8h3M3 22h7m10 0h7M10 13h10m-8 3h6M12 7h6')]
    for idx,(n,co,d) in enumerate(imported):
        x=1130+idx*99; q.rect(x,294,91,82,p['row'],5,p['line'])
        q.add(f'<g transform="translate({x+31} 308)">'); q.path(d,co,1.55); q.add('</g>')
        q.txt(x+45,361,n,11,p['mute'],500,'middle')
    section(q,409,'LUCIDE')
    options=[('Activity','activity'),('Calendar','calendar-days'),('Clipboard','clipboard-list'),('Footprints','footprints'),('Layers','layers'),('Leaf','leaf'),('Link','link'),('Map pin','map-pin'),('Network','network'),('Notebook','notebook-pen'),('Ruler','ruler'),('Waves','waves')]
    for i,(label,ic) in enumerate(options):
        x=1130+(i%4)*73; y=423+(i//4)*76; selected=ic=='activity'
        q.rect(x,y,67,67,p['hover'] if selected else p['row'],5,p['accent'] if selected else p['line'])
        q.icon(ic,x+22,y+10,24,p['accent'] if selected else p['mute']); q.txt(x+33.5,y+55,label,9.7,p['ink'] if selected else p['mute'],500,'middle')
    q.line(1130,668,1417,668); q.txt(1132,697,'Activity',15,weight=650); q.txt(1132,718,'lucide:activity',11.5,p['low'],family='Adwaita Mono, monospace')
    q.icon('star',1398,685,18,p['mute']); q.rect(1130,743,133,30,p['row'],4,p['line']); q.txt(1196,762,'Replace graphic',12,p['mute'],600,'middle')
    q.rect(1130,809,290,30,p['hover'],4,p['line']); q.icon('upload',1210,816,16,p['accent']); q.txt(1235,829,'Import SVG…',12,p['ink'],600)

for name,mode,dark,selected in [('01-map',None,False,None),('02-style','style',False,'Monitoring'),('03-vectors','library',True,'Monitoring')]:
    q=Plate(dark); chrome(q,mode); canvas(q,mode is not None,selected)
    if mode=='style': inspector(q)
    if mode=='library': gallery(q)
    q.finish(name)


def responsive(name, width, height, dark, sheet=False):
    global W, H
    W, H = width, height
    q = Plate(dark)
    p = q.p
    phone = W < 600
    boundary = H-54 if not sheet else H-354
    q.rect(0,0,W,H,p['panel'])
    q.rect(0,0,W,100,p['chrome'])
    q.line(0,49,W,49)
    q.icon('menu',16,14,21); q.txt(53,31,'estuary.md',16,weight=650)
    if not phone: q.txt(W/2,30,'BigThoughts',14,p['low'],600,'middle')
    for i,ic in enumerate(['undo-2','redo-2','ellipsis']): q.icon(ic,W-134+i*49,14,21)
    tools=['corner-down-right','list-plus','share-2','message-square','paintbrush','shapes','list-tree','scan']
    if not phone: tools[3:3]=['paperclip','image']; tools.insert(8,'search')
    for i,ic in enumerate(tools):
        x=round((i+.5)*W/len(tools)) if phone else 34+i*52
        if sheet and ic=='paintbrush': q.rect(x-18,56,36,36,p['hover'],5)
        q.icon(ic,x-10,64,20)
    q.line(0,99,W,99)
    q.rect(0,100,W,boundary-100,p['bg'])
    q.add(f'<defs><pattern id="grid" width="15" height="15" patternUnits="userSpaceOnUse"><circle cx="1" cy="1" r=".7" fill="{p["dot"]}" opacity=".64"/></pattern><clipPath id="map"><rect y="100" width="{W}" height="{boundary-100}"/></clipPath></defs>')
    q.rect(0,100,W,boundary-100,'url(#grid)'); q.add('<g clip-path="url(#map)">')
    if phone:
        # Branch focus: keep text at reading size rather than shrinking an entire desktop.
        x=W*.29; y=(100+boundary)/2
        col=PALETTES[4][3 if dark else 0]; fill=PALETTES[4][4 if dark else 1]
        q.path(f'M-10 {y}H{x}',col,4)
        for i,s in enumerate(['Weekly surveys','Water level','Species log']):
            dy=y+(i-1)*(65 if sheet else 92)
            q.path(f'M{x+61} {y} C{x+100} {y} {W-191} {dy} {W-166} {dy} H{W-22}',col,1.7)
            q.txt(W-158,dy-10,s,15.5,weight=500)
            if i==0:q.icon('square-check',W-43,dy-24,15,col)
        q.rect(x-65,y-24,130,48,fill,9); q.icon('activity',x-55,y-10,20,col)
        q.txt(x-29,y+5,'Monitoring',15,col,650)
        q.rect(x-70,y-29,140,58,'none',12,col,1.3)
        q.circ(x+72,y,7,p['bg'],col,1.4);q.line(x+69,y,x+75,y,col,1.4)
        if not sheet:
            q.icon('chevron-left',13,119,17);q.txt(36,133,'Estuary restoration',13,p['mute'],550)
            q.path(f'M{x} {y+30} Q{x} {y+150} {W-140} {y+171}',p['low'],1.5,dash='5 5')
            q.txt(x+18,y+127,'feeds',12,p['low']);q.icon('arrow-up-right',W-129,y+155,16)
            q.txt(W-104,y+169,'Baseline',14,p['mute'],550)
    else:
        q.add(f'<g transform="translate({(W-1230*.87)/2} {(boundary+100-620*.87)/2}) scale(.87)">')
        # Reuse the same branch geometry, not a scaled desktop screenshot.
        base=Plate(dark); canvas(base,False,'Monitoring')
        first=next(i for i,s in enumerate(base.a) if s.startswith('<g transform="translate('))
        q.a.extend(base.a[first+1:-1]);q.add('</g>')
    q.add('</g>')
    if sheet:
        q.line(0,boundary,W,boundary);q.rect(W/2-18,boundary+9,36,4,p['line'],2)
        q.txt(20,boundary+44,'Style',17,weight=700);q.icon('x',W-40,boundary+26,20)
        for i,label in enumerate(['Map','Topic','Rules']):
            x=16+i*(W-32)/3
            if i==1:q.rect(x,boundary+61,(W-32)/3,36,p['hover'],5)
            q.txt(x+(W-32)/6,boundary+84,label,14,weight=600,anchor='middle')
        for i,(label,value) in enumerate([('Shape','Rounded'),('Font size','16 pt'),('Branch color','#547C9E')]):
            top=boundary+111+i*55;q.line(20,top,W-20,top);q.txt(20,top+33,label,15)
            if i==2:q.rect(W-143,top+18,20,20,'#547C9E',4)
            q.txt(W-51,top+33,value,14,p['mute'],500,'end');q.icon('chevron-right',W-39,top+20,16)
    q.rect(0,H-54,W,54,p['chrome']);q.line(0,H-54,W,H-54)
    q.icon('minus',15,H-36,18);q.txt(49,H-22,'100%' if phone else '87%',13,weight=600)
    q.icon('plus',99,H-36,18);q.icon('scan',150,H-36,18);q.icon('focus',201,H-36,18,p['accent'])
    if not phone:q.txt(W/2,H-22,'23 topics  /  1 relationship',13,p['low'],anchor='middle')
    q.circ(W-76,H-27,3,p['accent']);q.txt(W-65,H-22,'Saved',13,p['mute'])
    q.finish(name)

responsive('04-tablet',1024,768,False)
responsive('05-phone-focus',390,844,False)
responsive('06-phone-style',430,932,True,True)
