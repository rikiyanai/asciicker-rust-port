# The 5x5 item rig supplies the original editor metadata and height ramp only.
import gzip, struct
from pathlib import Path
root = Path('assets/sprites')
data = bytearray(gzip.decompress((root/'item-sword.xp').read_bytes()))
assert struct.unpack_from('<iiII', data) == (-1,3,10,5)
# Two racing skis with red tips, white boots and cyan runners.
pattern = [' /  /',' /  /',' o  o','/  / ','/  / ']
for x in range(10):
    for y in range(5):
        row = y if x<5 else 4-y
        ch = pattern[row][x%5]
        color = (255,65,43) if row==0 else (240,255,255) if ch=='o' else (30,210,255)
        cell = (32,0,0,0,255,0,255) if ch==' ' else (254 if ch=='o' else 219,*color,18,50,105)
        struct.pack_into('<I6B',data,1532-500+10*(5*x+y),*cell)
(root/'item-skis.xp').write_bytes(gzip.compress(data,mtime=0))
