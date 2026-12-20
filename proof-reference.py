"""Generate test-only RGB and CMYK proof targets from Ghostscript ICC files using LittleCMS 2."""
import ctypes as c
from itertools import product
from pathlib import Path
base=Path('target/icc/usr/share/color/icc/ghostscript')
lib=c.CDLL('liblcms2.so.2')
P,U=c.c_void_p,c.c_uint32
def bind(name,ret,*args):
    f=getattr(lib,'cms'+name)
    f.argtypes=args
    f.restype=ret
    return f
srgb=bind('Create_sRGBProfile',P)()
profile=bind('OpenProfileFromFile',P,c.c_char_p,c.c_char_p)
transform=bind('CreateTransform',P,P,U,P,U,U,U)
apply=bind('DoTransform',None,P,P,P,U)
delete=bind('DeleteTransform',None,P)
close=bind('CloseProfile',c.c_int,P)
rgb=(4<<16)|(3<<3)|1
cmyk=(6<<16)|(4<<3)|1
data=bytes(v for pixel in product([0,24,64,96,128,160,192,232,255],repeat=3) for v in pixel)
n=len(data)//3
(base/'chart.rgb').write_bytes(data)
for name,fmt in [('default_cmyk',cmyk),('a98',rgb)]:
    pr=profile(bytes(base/(name+'.icc')),b'r')
    assert pr
    for intent in [0,1,2]:
        a=transform(srgb,rgb,pr,fmt,intent,0x100)
        b=transform(pr,fmt,srgb,rgb,1,0x100)
        assert a and b
        mid=c.create_string_buffer(n*4)
        out=c.create_string_buffer(n*3)
        apply(a,data,mid,n)
        apply(b,mid,out,n)
        (base/f'{name}-{intent}.rgb').write_bytes(out.raw)
        delete(a)
        delete(b)
    close(pr)
close(srgb)
print(n,'patches per proof reference')