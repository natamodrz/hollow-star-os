#!/usr/bin/env python3
"""roots.py <PEM bundle> <output>: writes the root certificates one after another in DER.

Hollow Star OS reads them from /system/config/roots.der to check HTTPS servers. The bundle comes
from the computer that builds the image (such as /etc/ssl/certs/ca-certificates.crt), so no
certificates are kept in the repository.
"""
import base64
import re
import sys

text = open(sys.argv[1], encoding="ascii", errors="ignore").read()
blocks = re.findall(r"-----BEGIN CERTIFICATE-----(.*?)-----END CERTIFICATE-----", text, re.S)
with open(sys.argv[2], "wb") as out:
    for block in blocks:
        out.write(base64.b64decode("".join(block.split())))
print(f"{len(blocks)} root certificates")
