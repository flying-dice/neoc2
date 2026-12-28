"""python3 compare.py LUTE NEOC CASES... : runs each case with both, and shows where output, errors or exit status differ.
A file has cases that start with `=== name`. In one, `--- FILE` starts another file; what comes first is main.luau.
-v also shows the output where both agree. Paths and addresses are left out, and the texts after `stacktrace:`."""
import os, re, subprocess, sys, tempfile
args = [a for a in sys.argv[1:] if a != "-v"]; verbose = "-v" in sys.argv
lute, neoc = args[:2]
def clean(text, folder):
    text = text.replace(folder + "/", "").replace("./", "")
    text = re.sub(r"0x[0-9a-f]{6,}", "PTR", text)
    text = re.sub(r"\n?stacktrace:\n((\[C\]|\S+\.luau:\d+)( function \S+)?\n)*\n?", " <stacktrace>\n", text)
    return text
def run(command, folder, env=None):
    try:
        r = subprocess.run(command + ["main.luau"], cwd=folder, stdin=subprocess.DEVNULL, capture_output=True, timeout=10)
        status = r.returncode; out, err = r.stdout, r.stderr
    except subprocess.TimeoutExpired as e:
        status = "HANGS (10 s)"; out, err = e.stdout or b"", e.stderr or b""
    out, err = (clean(b.decode("utf8", "replace"), folder) for b in (out, err))
    return "".join("  out| %s\n" % l for l in out.splitlines()) + "".join("  err| %s\n" % l for l in err.splitlines()) + "  status %s\n" % status
same = different = 0
for name in args[2:]:
    for case in re.split(r"^=== ", open(name).read(), flags=re.M)[1:]:
        title, body = case.split("\n", 1)
        parts = re.split(r"^--- (.*)\n", body, flags=re.M)
        with tempfile.TemporaryDirectory() as folder:
            folder = os.path.realpath(folder)
            for file, text in zip(["main.luau"] + parts[1::2], parts[0::2]):
                os.makedirs(os.path.dirname(os.path.join(folder, file)), exist_ok=True)
                open(os.path.join(folder, file), "w").write(text)
            a = run([lute, "run"], folder); b = run([neoc, "-A"], folder)
        if a == b:
            same += 1
            if verbose: print("SAME  %s\n%s" % (title, a))
        else:
            different += 1; print("DIFF  %s\n lute:\n%s neoc:\n%s" % (title, a, b))
print(same, "the same,", different, "different")
