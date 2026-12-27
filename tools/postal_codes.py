#!/usr/bin/env python3
"""Makes the table of Japanese postal codes that the server has built in.

    curl -O https://download.geonames.org/export/zip/JP.zip
    python3 tools/postal_codes.py JP.zip

Reads the postal codes of GeoNames (CC BY 4.0) and writes crates/server/data/postal_codes.bin, which has for
each code the cell of 0.05 degrees that it is in, and nothing else. The same input gives the same file. After
an update, change the date and the numbers in crates/server/data/SOURCES.md, and the number of codes in the
test of crates/server/src/weather/place.rs.

The table is a list of runs. In a run are codes that follow each other without a gap and are in the same cell.
Each run is four numbers in LEB128, the last two in zigzag:

    codes that are left out since the run before
    codes in the run - 1
    row - row of the run before
    column - column of the run before

A row is latitude / 0.05 and a column longitude / 0.05, both rounded down. Before the first run, everything
is 0.
"""

import argparse
import hashlib
import statistics
import sys
import zipfile
from collections import defaultdict
from pathlib import Path

TABLE = Path(__file__).resolve().parent.parent / "crates/server/data/postal_codes.bin"

# Of a degree. The source has no more than four decimals, so everything is calculated without rounding.
UNITS = 10_000
CELL = UNITS // 20


def units(degrees: str) -> int:
    whole, _, decimals = degrees.partition(".")
    if not whole.isdecimal() or len(decimals) > 4:
        sys.exit(f"{degrees} is not a place in Japan with up to four decimals")
    return int(whole) * UNITS + int(decimals.ljust(4, "0"))


def read(archive: Path) -> dict[int, list[tuple[int, int]]]:
    """The places of each code. Some have several, since every place name has a line."""
    places = defaultdict(list)
    with zipfile.ZipFile(archive) as files, files.open("JP.txt") as lines:
        for line in lines:
            fields = line.decode("utf-8").rstrip("\n").split("\t")
            code = fields[1].replace("-", "")
            if fields[0] != "JP" or len(code) != 7 or not code.isdecimal():
                sys.exit(f"{fields[0]} {fields[1]} is not a Japanese postal code")
            places[int(code)].append((units(fields[9]), units(fields[10])))
    return places


def cell_of(places: list[tuple[int, int]]) -> tuple[int, int]:
    """The cell of the median, so that one place far away does not matter if there are others."""
    row, column = (int(statistics.median(axis) // CELL) for axis in zip(*places))
    return row, column


def leb128(number: int) -> bytes:
    encoded = bytearray()
    while number >= 0x80:
        encoded.append(number & 0x7F | 0x80)
        number >>= 7
    encoded.append(number)
    return bytes(encoded)


def zigzag(number: int) -> int:
    return number * 2 if number >= 0 else -number * 2 - 1


def encode(cells: dict[int, tuple[int, int]]) -> bytes:
    runs: list[list] = []
    for code in sorted(cells):
        if runs and runs[-1][1] == code - 1 and runs[-1][2] == cells[code]:
            runs[-1][1] = code
        else:
            runs.append([code, code, cells[code]])
    table = bytearray()
    next_code, row, column = 0, 0, 0
    for first, last, cell in runs:
        table += leb128(first - next_code) + leb128(last - first)
        table += leb128(zigzag(cell[0] - row)) + leb128(zigzag(cell[1] - column))
        next_code, (row, column) = last + 1, cell
    return bytes(table)


def main() -> None:
    parser = argparse.ArgumentParser(description="Makes the table of postal codes for the server.")
    parser.add_argument("archive", type=Path, help="JP.zip of GeoNames")
    parser.add_argument("--output", type=Path, default=TABLE)
    arguments = parser.parse_args()

    cells = {code: cell_of(places) for code, places in read(arguments.archive).items()}
    table = encode(cells)
    arguments.output.write_bytes(table)
    print(f"source  SHA-256 {hashlib.sha256(arguments.archive.read_bytes()).hexdigest()}")
    print(f"table   {len(cells)} codes in {len(set(cells.values()))} cells, {len(table)} bytes")


if __name__ == "__main__":
    main()
