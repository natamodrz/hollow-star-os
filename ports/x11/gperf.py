#!/usr/bin/env python3
"""Stands for gperf when fontconfig is built: the same functions, but they compare each name.

  gperf ... <file.gperf>     the C code of the table in the file
  gperf ... < words          the C code that configure reads for the type of a length
"""

import re
import sys

files = [a for a in sys.argv[1:] if a.endswith(".gperf")]
if not files:
    print("#include <string.h>\nconst char *in_word_set(const char *str, size_t len) { return 0; }")
    sys.exit()
head, rows = open(files[0], encoding="utf-8").read().split("%%")[:2]
define = dict(re.findall(r"%define (\S+)-name (\S+)", head))
kind = re.search(r"struct (\w+)", head)[1]
code = re.search(r"%\{(.*?)%\}", head, re.S)
own = re.search(r"struct \w+ \{.*?\};", head.replace(code[0], ""), re.S)
rows = [row.rsplit(",", 1) for row in rows.splitlines() if "," in row]
same = "!gperf_case_strcmp(str, names[i])" if "%ignore-case" in head else "!strncmp(str, names[i], len) && !names[i][len]"
names = "".join(f"    {name},\n" for name, _ in rows)
values = "".join(f"    {{0, {value.strip()}}},\n" for _, value in rows)
print(f"""#include <string.h>
#include <fontconfig/fontconfig.h>
{code[1]}{own[0] if own else ""}
static unsigned int {define["hash-function"]}(const char *str, FC_GPERF_SIZE_T len) {{ return len; }}
static const struct {kind} *{define["lookup-function"]}(const char *str, FC_GPERF_SIZE_T len) {{
  static const char *const names[] = {{
{names}  }};
  static const struct {kind} values[] = {{
{values}  }};
  for (unsigned i = 0; i < sizeof names / sizeof *names; i++)
    if ({same}) return &values[i];
  return 0;
}}""")
