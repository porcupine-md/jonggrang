#!/usr/bin/env python3
"""Generates src/jonggrang_sdk/_tools.py from docs/api/jonggrang-api.json:
a TypedDict of parameters and a typed method per operator tool, async
(``AsyncTools``) and sync (``SyncTools``), docstrings from the spec.

    python3 scripts/gen.py            # rewrite _tools.py
    python3 scripts/gen.py --check    # exit 1 when _tools.py is stale

Unknown keys in the spec are ignored (format 1 only grows).
"""

from __future__ import annotations

import json
import keyword
import sys
import textwrap
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
SPEC = ROOT.parent.parent / "docs" / "api" / "jonggrang-api.json"
OUT = ROOT / "src" / "jonggrang_sdk" / "_tools.py"


def py_name(prop: str) -> str:
    n = prop.replace("-", "_")
    return n + "_" if keyword.iskeyword(n) or n in ("self",) else n


def camel(name: str) -> str:
    return "".join(p.capitalize() for p in name.split("_"))


def py_type(schema: dict) -> str:
    if "enum" in schema:
        return "Literal[" + ", ".join(json.dumps(v) for v in schema["enum"]) + "]"
    t = schema.get("type")
    if t == "string":
        return "str"
    if t == "boolean":
        return "bool"
    if t == "integer":
        return "int"
    if t == "number":
        return "float"
    if t == "array":
        return f"List[{py_type(schema.get('items') or {})}]"
    if t == "object":
        return "Dict[str, Any]"
    return "Any"


def titled(tools: list) -> list:
    """Every titled object in the result schemas, dependencies first (one
    shape per title)."""
    seen: dict = {}
    order: list = []

    def walk(s: object) -> None:
        if not isinstance(s, dict):
            return
        for sub in s.get("properties", {}).values():
            walk(sub)
        if "items" in s:
            walk(s["items"])
        if s.get("type") == "object":
            title = s.get("title")
            if not title:
                raise SystemExit(f"gen: an object without a title: {s}")
            if title in seen:
                if seen[title] != s:
                    raise SystemExit(f"gen: two shapes titled {title}")
                return
            seen[title] = s
            order.append(s)

    for t in tools:
        walk(t.get("result", {}).get("schema"))
    return order


def result_type(s: dict) -> str:
    """The Python type of a result.schema value."""
    if s.get("type") == "object":
        return s["title"]
    t = s.get("type")
    ts = t if isinstance(t, list) else [t]
    names = []
    for x in ts:
        if x == "null":
            continue
        if x == "array":
            names.append(f"List[{result_type(s.get('items') or {})}]")
        else:
            names.append({"string": "str", "integer": "int", "number": "float", "boolean": "bool"}.get(x, "Any"))
    base = names[0] if len(names) == 1 else "Union[" + ", ".join(names) + "]"
    return f"Optional[{base}]" if "null" in ts else base


def result_types(tools: list) -> list:
    """A TypedDict per titled result object (a plain dict at runtime)."""
    out = []
    for s in titled(tools):
        name = s["title"]
        props = s.get("properties", {})
        req = set(s.get("required", []))
        rq = [(k, v) for k, v in props.items() if k in req]
        op = [(k, v) for k, v in props.items() if k not in req]
        what = s.get("description") or name
        if not all(k.isidentifier() and not keyword.iskeyword(k) for k in props):
            # A key such as `from` cannot be a class field: functional
            # TypedDicts for the required and optional keys, joined.
            fields_r = ", ".join(f"{k!r}: {result_type(v)!r}" for k, v in rq)
            fields_o = ", ".join(f"{k!r}: {result_type(v)!r}" for k, v in op)
            out.append(f"_{name}Required = TypedDict('_{name}Required', {{{fields_r}}})")
            out.append(f"_{name}Optional = TypedDict('_{name}Optional', {{{fields_o}}}, total=False)")
            out += ["", ""]
            out.append(f"class {name}(_{name}Required, _{name}Optional):")
            out.append(doc(what, "    ").rstrip("\n"))
            out += ["", ""]
            continue
        out.append(f"class _{name}Required(TypedDict):")
        out += [f"    {k}: {result_type(v)}" for k, v in rq] or ["    pass"]
        out += ["", ""]
        out.append(f"class {name}(_{name}Required, total=False):")
        out.append(doc(what, "    ").rstrip("\n"))
        for k, v in op:
            out.append(f"    {k}: {result_type(v)}")
        out += ["", ""]
    return out


def doc(text: str, indent: str) -> str:
    """A docstring: each line wrapped on its own (continuations indented
    under it), blank lines kept empty."""
    width = 88 - len(indent)
    out = []
    for line in text.split("\n"):
        if not line.strip():
            out.append("")
            continue
        lead = line[: len(line) - len(line.lstrip())]
        out += textwrap.wrap(
            line.strip(), width, initial_indent=lead, subsequent_indent=(lead + "    ") if lead else ""
        )
    body = "\n".join((indent + x) if x else "" for x in out).lstrip()
    if len(out) == 1:
        return f'{indent}"""{body}"""\n'
    return f'{indent}"""{body}\n{indent}"""\n'


def method_doc(t: dict) -> str:
    lines = [t.get("description", "").strip()]
    props = t["inputSchema"].get("properties", {})
    if props:
        lines.append("")
        lines.append("Args:")
        for k, v in props.items():
            lines.append(f"    {py_name(k)}: {v.get('description', '').strip()}")
    res = t.get("result", {})
    if res.get("description"):
        lines += ["", "Returns: " + res["description"].strip()]
    modes = t.get("modes")
    if modes:
        lines += ["", "Modes: " + ", ".join(modes) + "."]
    confirm = (t.get("confirm") or {}).get("control")
    if confirm and confirm != "never":
        lines.append(f"Confirm in control mode: {confirm}.")
    errs = t.get("errors") or []
    if errs:
        lines.append("Errors: " + "; ".join(errs))
    text = "\n".join(lines).replace("\\", "\\\\").replace('"""', "'''")
    return text


def gen(spec: dict) -> str:
    tools = sorted(spec["operator"]["tools"], key=lambda t: t["name"])
    out = [
        '"""Typed operator tools. GENERATED by scripts/gen.py from',
        "docs/api/jonggrang-api.json: do not edit by hand.",
        '"""',
        "",
        "# fmt: off",
        "from __future__ import annotations",
        "",
        "from typing import TYPE_CHECKING, Any, Awaitable, Dict, List, Literal, Optional, TypedDict, TypeVar, Union",
        "",
        "if TYPE_CHECKING:",
        "    _T = TypeVar('_T')",
        "",
        f"SPEC_FORMAT = {spec.get('format')!r}",
        "",
        "# name -> (result is JSON, takes project, python argument -> wire key)",
        "TOOLS: Dict[str, Any] = {",
    ]
    for t in tools:
        props = t["inputSchema"].get("properties", {})
        names = {py_name(k): k for k in props}
        out.append(
            f"    {t['name']!r}: ({t.get('result', {}).get('content') == 'json'}, "
            f"{'project' in props}, {names!r}),"
        )
    out += ["}", "", ""]

    # Result types (unknown keys a newer host adds may be present).
    out.append("# tool -> the name of its typed result (a TypedDict below)")
    out.append("RESULT_TYPES: Dict[str, str] = {")
    for t in tools:
        sch = t.get("result", {}).get("schema")
        if sch:
            out.append(f"    {t['name']!r}: {sch['title']!r},")
    out += ["}", "", ""]
    out += result_types(tools)
    names = ["TOOLS", "RESULT_TYPES"] + [x["title"] for x in titled(tools)]
    out.append("# What `from jonggrang_sdk import *` and the package re-export.")
    out.append("__all__ = [" + ", ".join(repr(n) for n in names) + "]")
    out += ["", ""]

    # TypedDicts
    for t in tools:
        schema = t["inputSchema"]
        props = schema.get("properties", {})
        req = set(schema.get("required", []))
        cname = camel(t["name"]) + "Params"
        rq = [(k, v) for k, v in props.items() if k in req]
        op = [(k, v) for k, v in props.items() if k not in req]
        safe = all(k.isidentifier() and not keyword.iskeyword(k) for k in props)
        if not safe:
            fields_r = ", ".join(f"{k!r}: {py_type(v)}" for k, v in rq)
            fields_o = ", ".join(f"{k!r}: {py_type(v)}" for k, v in op)
            out.append(f"_{cname}Required = TypedDict('_{cname}Required', {{{fields_r}}})")
            out.append(
                f"{cname} = TypedDict('{cname}', {{{fields_o}}}, total=False)  # type: ignore[misc]"
            )
            out += [f"{cname}.__doc__ = 'Parameters of {t['name']}.'", "", ""]
            continue
        out.append(f"class _{cname}Required(TypedDict):")
        out += [f"    {k}: {py_type(v)}" for k, v in rq] or ["    pass"]
        out += ["", ""]
        out.append(f"class {cname}(_{cname}Required, total=False):")
        out.append(f'    """Parameters of ``{t["name"]}``."""')
        for k, v in op:
            out.append(f"    {k}: {py_type(v)}")
        out += ["", ""]

    def sig(t: dict) -> str:
        schema = t["inputSchema"]
        props = schema.get("properties", {})
        req = [k for k in schema.get("required", []) if k in props]
        parts = ["self"]
        parts += [f"{py_name(k)}: {py_type(props[k])}" for k in req]
        opt = [k for k in props if k not in req]
        if opt:
            parts.append("*")
            parts += [f"{py_name(k)}: Optional[{py_type(props[k])}] = None" for k in opt]
        return ", ".join(parts)

    def call_args(t: dict) -> str:
        props = t["inputSchema"].get("properties", {})
        return "{" + ", ".join(f"{k!r}: {py_name(k)}" for k in props) + "}"

    def ret(t: dict) -> str:
        sch = t.get("result", {}).get("schema")
        if sch:
            return str(sch["title"])
        return "Any" if t.get("result", {}).get("content") == "json" else "str"

    out.append("class AsyncTools:")
    out.append('    """One ``async`` method per operator tool (mixed into ``Operator``)."""')
    out.append("")
    out.append("    async def _tool(self, name: str, args: Dict[str, Any], is_json: bool, has_project: bool) -> Any:  # noqa: E501")
    out.append("        raise NotImplementedError")
    for t in tools:
        props = t["inputSchema"].get("properties", {})
        is_json = t.get("result", {}).get("content") == "json"
        out.append("")
        out.append(f"    async def {t['name']}({sig(t)}) -> {ret(t)}:")
        out.append(doc(method_doc(t), "        ").rstrip("\n"))
        out.append(
            f"        return await self._tool({t['name']!r}, {call_args(t)}, {is_json}, {'project' in props})"
        )
    out += ["", ""]
    out.append("class SyncTools:")
    out.append('    """The same methods, blocking (mixed into ``SyncOperator``)."""')
    out.append("")
    out.append("    def _run(self, aw: 'Awaitable[_T]') -> '_T':")
    out.append("        raise NotImplementedError")
    out.append("")
    out.append("    _op: Any")
    for t in tools:
        props = t["inputSchema"].get("properties", {})
        names = ", ".join(f"{py_name(k)}={py_name(k)}" for k in props)
        out.append("")
        out.append(f"    def {t['name']}({sig(t)}) -> {ret(t)}:")
        out.append(doc(method_doc(t), "        ").rstrip("\n"))
        out.append(f"        return self._run(self._op.{t['name']}({names}))")
    out.append("")
    return "\n".join(out)


def main() -> int:
    spec = json.loads(SPEC.read_text())
    text = gen(spec)
    if "--check" in sys.argv:
        if not OUT.exists() or OUT.read_text() != text:
            print(f"{OUT} is stale: run python3 scripts/gen.py", file=sys.stderr)
            return 1
        return 0
    OUT.write_text(text)
    print(f"wrote {OUT} ({len(spec['operator']['tools'])} tools)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
