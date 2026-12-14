#!/usr/bin/env python3
"""Build data/places.tsv.gz, the place names lazyfile looks up for `$P` (rename by
place), from GeoNames' free data (CC BY 4.0, https://www.geonames.org/).

Download into a folder of your choice, from https://download.geonames.org/export/dump/:
cities15000.zip, admin1CodesASCII.txt, countryInfo.txt. Then:

    python3 tools/places.py <that folder> data/places.tsv.gz

Lines (tab-separated, UTF-8):
    C  <country code>  <country name>
    R  <country code>.<region code>  <region name>
    P  <latitude × 100>  <longitude × 100>  <city>  <country code>  <region code>

City districts (feature code PPLX) are left out: the city names the place.
"""
import gzip
import sys
import zipfile
from pathlib import Path

src, out = Path(sys.argv[1]), Path(sys.argv[2])
lines = ["#lazyfile-places 1\tGeoNames, CC BY 4.0, https://www.geonames.org/"]
for l in (src / "countryInfo.txt").read_text(encoding="utf-8").splitlines():
    if l and not l.startswith("#"):
        f = l.split("\t")
        lines.append(f"C\t{f[0]}\t{f[4]}")
for l in (src / "admin1CodesASCII.txt").read_text(encoding="utf-8").splitlines():
    f = l.split("\t")
    if len(f) >= 2:
        lines.append(f"R\t{f[0]}\t{f[1]}")
text = zipfile.ZipFile(src / "cities15000.zip").read("cities15000.txt").decode("utf-8")
# districts of a city (PPLX: "Mitte" for central Berlin), abandoned, destroyed and
# historical places aren't what a photo's place should say
SKIP = {"PPLX", "PPLQ", "PPLW", "PPLH"}
for l in text.splitlines():
    f = l.split("\t")
    if f[7] in SKIP:
        continue
    lines.append(f"P\t{round(float(f[4]) * 100)}\t{round(float(f[5]) * 100)}\t{f[1]}\t{f[8]}\t{f[10]}")
out.write_bytes(gzip.compress(("\n".join(lines) + "\n").encode("utf-8"), 9, mtime=0))
print(out, out.stat().st_size, "bytes,", len(lines), "lines")
