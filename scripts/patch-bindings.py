#!/usr/bin/env python3
"""Speed up the Swift bindings UniFFI generates.

UniFFI reads every integer, and every float, with `Data.copyBytes`, which
costs most of the time a snapshot takes to cross into Swift: ~20,000 calls a
tick. A direct unaligned load gives the same value. The bounds check stays.

Fails when the generated function isn't the expected one, so a UniFFI update
can't drop the patch silently.
"""

import sys

BEFORE = """\
    if T.self == UInt8.self {
        let value = reader.data[reader.offset]
        reader.offset += 1
        return value as! T
    }
    var value: T = 0
    let _ = withUnsafeMutableBytes(of: &value, { reader.data.copyBytes(to: $0, from: range)})
    reader.offset = range.upperBound
    return value.bigEndian
"""

AFTER = """\
    // Patched by scripts/patch-bindings.py.
    let start = range.lowerBound - reader.data.startIndex
    let value = reader.data.withUnsafeBytes { $0.loadUnaligned(fromByteOffset: start, as: T.self) }
    reader.offset = range.upperBound
    return T(bigEndian: value)
"""

path = sys.argv[1]
with open(path, encoding="utf-8") as f:
    source = f.read()
if source.count(BEFORE) != 1:
    sys.exit(
        f"error: {path}: UniFFI's readInt has changed; update scripts/patch-bindings.py"
    )
with open(path, "w", encoding="utf-8") as f:
    f.write(source.replace(BEFORE, AFTER))
