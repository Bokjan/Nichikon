# Data that comes from elsewhere

`postal_codes.bin` is **not** under the MIT licence of the rest of this repository.

| | |
|---|---|
| Content | For each Japanese postal code the cell of 0.05° (about 5 km) that it is in |
| Source | Postal codes of [GeoNames](https://www.geonames.org/), `https://download.geonames.org/export/zip/JP.zip` of 2026-12-27, SHA-256 `0cb3a43cfa40261f1a86d43fdb6a5b5643db5893e0adad85a3094e153ae839e2` |
| Licence | [Creative Commons Attribution 4.0](https://creativecommons.org/licenses/by/4.0/), also for this file. Provided by GeoNames "as is", without any warranty |
| Changes | Only the codes and their places are left, without any names. Of a code with several places, the median is taken. Places are rounded down to cells, and written in a compact form |
| Size | 142,577 codes in 7,951 cells, 205,225 bytes, SHA-256 `89b0addba2d2a9c1dbdbe437465d2a92b04b1c34c9fc7dbbe46e069d3cd19d87` |

`tools/postal_codes.py` makes it and describes the format.

**How exact it is.** Many codes have only the place of their city or ward: 44 % share theirs with ten or more others. Compared with another source (207 codes), half of the places were within 1.1 km, 78 % within 5 km and 86 % within 10 km, and the worst was 32 km away. So a cell is roughly where a home is, and nothing may promise more.
