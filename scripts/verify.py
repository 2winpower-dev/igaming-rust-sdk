"""Independent wire and JSON Schema oracle. No imports from the model generator."""
import copy
import json
import math
import struct
from decimal import Decimal
import os
import subprocess
import tempfile
from pathlib import Path
from urllib.parse import urlsplit, parse_qsl

import yaml
from jsonschema import Draft202012Validator, FormatChecker, validators


class OracleLoader(yaml.SafeLoader):
    """Retain the exact fractional bounds independently of the generator."""


OracleLoader.add_constructor("tag:yaml.org,2002:float",
                             lambda loader, node: Decimal(loader.construct_scalar(node)))


def exact_integer(checker, value):
    if isinstance(value, Decimal):
        return value.is_finite() and value == value.to_integral_value()
    return Draft202012Validator.TYPE_CHECKER.is_type(value, "integer")


ExactValidator = validators.extend(
    Draft202012Validator,
    type_checker=Draft202012Validator.TYPE_CHECKER.redefine("integer", exact_integer),
)


def encode(value):
    """Write Decimal as JSON numbers without rounding through binary64."""
    if isinstance(value, Decimal):
        assert value.is_finite()
        return str(value)
    if isinstance(value, dict):
        return "{" + ",".join(json.dumps(k) + ":" + encode(v) for k, v in value.items()) + "}"
    if isinstance(value, list):
        return "[" + ",".join(map(encode, value)) + "]"
    assert not isinstance(value, float)
    return json.dumps(value, allow_nan=False)


PATHS = {
    "GEO": "/v1/geo",
    "PROVIDERS": "/v1/providers",
    "CATALOG": "/v1/catalog",
    "SEARCH": "/v1/games/search",
    "WAGERING": "/v1/calculate/wagering",
    "REPORT": "/v1/compliance-report",
}


def resolve(doc, node):
    if "$ref" in node:
        assert set(node) <= {"$ref", "description", "title", "examples", "example"}, node
        ref = node["$ref"]
        assert ref.startswith("#/components/schemas/")
        return doc["components"]["schemas"][ref.split("/")[-1]]
    return node


def seed(doc, schema):
    """Populate every nested property, including non-null alternatives."""
    s = resolve(doc, schema)
    if "anyOf" in s:
        return seed(doc, s["anyOf"][0])
    if "const" in s:
        return s["const"]
    if "enum" in s:
        return s["enum"][0]
    if s["type"] == "object":
        return {k: seed(doc, v) for k, v in s.get("properties", {}).items()}
    if s["type"] == "array":
        return [seed(doc, s["items"])]
    if s.get("format") == "date":
        return "2024-02-29"
    if "pattern" in s:
        return "BR" if s.get("maxLength") == 2 else "https://example.org"
    return {"integer": 1, "number": Decimal("1.25"), "boolean": True, "string": "x"}[s["type"]]


def variants(doc, schema, value):
    """Mutate one condition at a time, traversing array items and references."""
    s = resolve(doc, schema)
    yield None
    if "anyOf" in s:
        yield from variants(doc, s["anyOf"][0], value)
        return
    kind = s["type"]
    yield "wrong" if kind != "string" else 1
    if kind == "object":
        yield {**value, "extra_key": False}
        for name, prop in s.get("properties", {}).items():
            yield {k: v for k, v in value.items() if k != name}
            for alt in variants(doc, prop, value[name]):
                yield {**value, name: alt}
    elif kind == "array":
        yield []
        for alt in variants(doc, s["items"], value[0]):
            yield [alt]
        if "maxItems" in s:
            yield value * s["maxItems"]
            yield value * (s["maxItems"] + 1)
    elif kind == "string":
        if "enum" in s or "const" in s:
            yield "invalid"
            yield from s.get("enum", [])
        if "minLength" in s:
            yield ""
        if "maxLength" in s:
            for length in (s["maxLength"], s["maxLength"] + 1):
                prefix = "https://" if value.startswith("https://") else ""
                yield prefix + ("A" if value == "BR" else "\U0001f600") * (length - len(prefix))
        if "pattern" in s:
            yield "aB" if value == "BR" else "https:///missing"
        if s.get("format") == "date":
            yield "2025-02-29"
    elif kind == "integer":
        yield Decimal("1.5")
    if "minimum" in s:
        yield s["minimum"]
        yield s["minimum"] - 1


def validator(doc, schema):
    return ExactValidator({"components": doc["components"], **schema},
                                 format_checker=FormatChecker())


def validate_wire(doc, wire):
    assert set(doc["paths"]) == set(PATHS.values())
    assert set(wire) == set(PATHS) | {"DEFAULT"}
    for key, capture in wire.items():
        path = PATHS["SEARCH" if key == "DEFAULT" else key]
        parts = urlsplit(capture["target"])
        assert parts.path == "/prefix" + path
        (method, op), = doc["paths"][path].items()
        assert method.upper() == capture["method"]
        assert list(op["responses"]["200"]["content"]) == [capture["accept"]]
        params = op.get("parameters", [])
        actual = parse_qsl(parts.query, keep_blank_values=True, strict_parsing=True)
        if key in ("SEARCH", "DEFAULT"):
            (q,) = params
            assert q["required"] is False and q["schema"]["default"] == ""
            assert actual == ([] if key == "DEFAULT" else [(q["name"], "a &+#")])
        elif key in ("GEO", "REPORT"):
            (country,) = params
            assert country["required"] and actual == [(country["name"], "BR")]
            validator(doc, country["schema"]).validate("BR")
        else:
            assert not params and not actual
        for p in params:
            assert p["in"] == "query" and p["schema"]["type"] == "string"
        if "requestBody" in op:
            req = op["requestBody"]
            assert req["required"] and list(req["content"]) == [capture["type"]]
            schema = req["content"][capture["type"]]["schema"]
            payload = json.loads(capture["body"], parse_float=Decimal, parse_int=Decimal)
            validator(doc, schema).validate(payload)
            assert payload["wagering_type"] == resolve(doc, schema)["properties"]["wagering_type"]["default"]
        else:
            assert capture["body"] == "" and capture["type"] is None


def rust_result(kind, value):
    """Apply SDK representation limits only after exact schema validation."""
    if kind == "integer":
        if -(2**63) <= value < 2**63:
            return str(int(value))
        return None
    assert kind == "number"
    # The SDK canonicalizes mathematical zero to positive zero.
    rounded = float(value) if value else 0.0
    if not math.isfinite(rounded) or (value and rounded == 0):
        return None
    return struct.pack(">d", rounded).hex()


def numeric_cases(doc):
    # Independent expected mathematical integrality for each source spelling.
    whole = [
        "1.0", "9007199254740993", "9007199254740993.0", "-0", "-0.0",
        "-9223372036854775808", "9223372036854775807",
        "-9223372036854775809", "9223372036854775808", "1" + "0" * 80,
        "100e-2", "9.223372036854775807e18", "-92233720368547758080e-1",
        "1e400", "-1e400",
    ]
    around = ["0.49999999999999999999999", "0.5", "0.50000000000000000000001"]
    fractional = [
        "1.00000000000000001", "0.99999999999999999", "9007199254740992.1",
        "1e-400", "-1e-400", "5e-324", "-5e-324", *around,
    ]
    for keyword, expected in (
        ("minimum", [False, True, True]), ("maximum", [True, True, False]),
        ("exclusiveMinimum", [False, False, True]),
        ("exclusiveMaximum", [True, False, False]),
    ):
        rule = validator(doc, {"type": "number", keyword: Decimal("0.5")})
        assert [rule.is_valid(Decimal(n)) for n in around] == expected, keyword

    cases = []
    for model, key in (("ProviderListResponse", "total_providers"),
                       ("WageringCalculationResponse", "house_edge_percent")):
        schema = doc["components"]["schemas"][model]
        kind = schema["properties"][key]["type"]
        oracle = validator(doc, schema)
        base = seed(doc, schema)
        del base[key]
        prefix = encode(base)[:-1] + "," + json.dumps(key) + ":"
        for raw in whole + fractional:
            body = prefix + raw + "}"
            sample = json.loads(body, parse_float=Decimal, parse_int=Decimal)
            value = sample[key]
            assert value.as_tuple() == Decimal(raw).as_tuple()
            valid = oracle.is_valid(sample)
            assert valid == (kind == "number" or raw in whole), (kind, raw)
            expected = rust_result(kind, value) if valid else None
            cases.append((kind, body, expected))
    return cases


def run_wire(root, cases, numbers):
    with tempfile.TemporaryDirectory(dir=root) as workspace:
        env = os.environ.copy()
        for name, records in (("SDK_CONTRACT_CASES", cases), ("SDK_NUMERIC_CASES", numbers)):
            path = Path(workspace) / (name + ".json")
            path.write_text(json.dumps(records), encoding="utf8")
            env[name] = str(path)
        return subprocess.run(
            ["cargo", "test", "--locked", "--offline", "--test", "http",
             "contract_wire", "--", "--exact", "--nocapture"],
            cwd=root, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            text=True, encoding="utf8", errors="replace")


def verify(root):
    doc = yaml.load((root / "openapi.yaml").read_text(encoding="utf8"), Loader=OracleLoader)
    cases = []
    for key, path in PATHS.items():
        op, = doc["paths"][path].values()
        entries = [(key, op["responses"]["200"]["content"])]
        if "requestBody" in op:
            entries.append(("REQUEST", op["requestBody"]["content"]))
        for name, content in entries:
            (mime, media), = content.items()
            schema = media["schema"]
            oracle = validator(doc, schema)
            base = seed(doc, schema)
            oracle.validate(base)
            documents = [base, *variants(doc, schema, base)]
            for sample in documents:
                cases.append((name, mime, encode(sample), oracle.is_valid(sample)))
    numbers = numeric_cases(doc)
    test = run_wire(root, cases, numbers)
    if (test.returncode or f"CASES {len(cases)}" not in test.stdout
            or f"NUMERIC {len(numbers)}" not in test.stdout):
        raise SystemExit(test.stdout)
    kind, body, correct = numbers[0]
    assert correct == "1"
    negative = run_wire(root, [], [(kind, body, "2")])
    if negative.returncode == 0 or "numeric oracle mismatch at 0" not in negative.stdout:
        raise SystemExit("Negative control did not fail as expected: " + negative.stdout)
    print(f"Verified {len(numbers)} exact wire numbers, 12 bound checks and negative control.")
    records = [json.loads(x[5:]) for x in test.stdout.splitlines() if x.startswith("WIRE ")]
    assert len(records) == 7
    wire = {entry["key"]: entry for entry in records}
    validate_wire(doc, wire)
    for field, bad in [("name", "term"), ("required", True), ("default", "other")]:
        changed = copy.deepcopy(doc)
        query = changed["paths"][PATHS["SEARCH"]]["get"]["parameters"][0]
        target = query["schema"] if field == "default" else query
        target[field] = bad
        try:
            validate_wire(changed, wire)
        except AssertionError:
            continue
        raise AssertionError(f"Missed query mutation {field}")
    print(f"Verified 7 captures, {len(cases)} schema cases and 3 query mutations.")
