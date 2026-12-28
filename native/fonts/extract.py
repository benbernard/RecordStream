"""Pack the standard gd fonts, one byte per scanline, left pixel in bit zero."""
import ctypes as c
from pathlib import Path


class Font(c.Structure):
    _fields_ = [("count",c.c_int),("first",c.c_int),("w",c.c_int),("h",c.c_int),
                ("bits",c.POINTER(c.c_ubyte))]


gd = c.CDLL("libgd.so.3")
for name in ("Tiny","Small","Large"):
    getter = getattr(gd, "gdFontGet"+name)
    getter.restype = c.POINTER(Font)
    font = getter().contents
    assert font.count==256 and font.first==0 and font.w<=8
    data = bytes(sum(font.bits[row*font.w+x]<<x for x in range(font.w))
                 for row in range(font.h * font.count))
    print(name,font.w,font.h,len(data))
    Path(__file__).with_name(name.lower()+".bin").write_bytes(data)
