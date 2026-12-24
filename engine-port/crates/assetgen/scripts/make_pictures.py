"""Draws the test pictures. usage: make_pictures.py FOLDER"""
import sys, random
from PIL import Image, ImageDraw
out = sys.argv[1]
def figure(d, x, y, w, h, hue, step):
    c = [(200,60,40),(60,160,70),(70,90,220),(220,190,60)][hue % 4]
    d.ellipse([x+w*0.3, y+1, x+w*0.7, y+h*0.35], fill=(230,190,150))
    d.rectangle([x+w*0.25, y+h*0.35, x+w*0.75, y+h*0.7], fill=c)
    d.rectangle([x+w*0.25+step, y+h*0.7, x+w*0.45+step, y+h-2], fill=(90,60,30))
    d.rectangle([x+w*0.55-step, y+h*0.7, x+w*0.75-step, y+h-2], fill=(40,40,120))
    d.line([x+w*0.3, y+h*0.4, x+w*0.7, y+h*0.65], fill=(255,255,255))
def sheet(cw, ch, cols, rows, bg, mode="RGB"):
    im = Image.new(mode, (cw*cols, ch*rows), bg); d = ImageDraw.Draw(im)
    for r in range(rows):
        for c in range(cols): figure(d, c*cw+1, r*ch+1, cw-3, ch-3, r+c, c % 3)
    return im
M = (255,0,255)
sheet(24,24,1,1,M).save(f"{out}/one24.png")
sheet(24,24,4,2,M).save(f"{out}/grid24.png")
sheet(48,48,3,2,M).save(f"{out}/grid48.png")
sheet(48,48,3,2,(0,0,0,0),"RGBA").save(f"{out}/alpha48.png")
sheet(24,24,4,2,(30,140,60)).save(f"{out}/green24.png")
im = sheet(48,48,3,2,(0,0,0,0),"RGBA")
px = im.load(); rnd = random.Random(7)
for y in range(im.height):
    for x in range(im.width):
        r,g,b,a = px[x,y]
        if a: px[x,y] = tuple(max(0,min(255,v+rnd.randint(-30,30))) for v in (r,g,b)) + (rnd.choice((90,127,128,200,255)),)
im.save(f"{out}/noisy48.png")
im = Image.new("RGB", (96, 72))
px = im.load()
for y in range(72):
    for x in range(96): px[x,y] = ((x*5)%256, (y*7)%256, (x*y)%256)
im.save(f"{out}/photo.png")
sheet(24,24,4,2,M).convert("P", palette=Image.ADAPTIVE).save(f"{out}/palette24.png")
sheet(24,24,3,1,(255,255,255)).convert("L").save(f"{out}/gray24.png")
sheet(48,48,3,2,M).save(f"{out}/jpeg48.jpg", quality=90)
# Two animations with sprites of unequal size, 12 px cells, 36 px cells, uneven rows, a soft background.
sheet(12,12,4,1,M).save(f"{out}/tiny12.png")
sheet(36,36,3,1,M).save(f"{out}/mid36.png")
im = sheet(24,24,4,2,M); im.paste(M, (72,24,96,48)); im.save(f"{out}/uneven24.png")
im = sheet(30,30,4,2,(200,210,220)); px = im.load(); rnd = random.Random(3)
for y in range(60):
    for x in range(120):
        if px[x,y] == (200,210,220): px[x,y] = tuple(v+rnd.randint(-3,3) for v in (200,210,220))
im.save(f"{out}/soft30.png")
im = Image.new("RGB", (72, 24)); px = im.load(); rnd = random.Random(5)
for y in range(24):
    for x in range(72): px[x,y] = tuple(rnd.randrange(256) for _ in range(3))
im.save(f"{out}/noise24.png")
im = Image.open(f"{out}/photo.png").crop((0,0,96,48)); d = ImageDraw.Draw(im); d.rectangle([0,0,95,3], fill=M); d.rectangle([30,10,50,30], fill=M); im.save(f"{out}/holes.png")
sheet(12,12,9,8,M).save(f"{out}/walk12.png")
