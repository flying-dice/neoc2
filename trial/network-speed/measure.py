"""Usage: measure.py LUTE NEOC PEER [RUNS]. Runs the scripts here in turn with both, and prints the medians."""
import os, statistics, subprocess, sys, tempfile, time, shutil, socket
here = os.path.dirname(os.path.abspath(__file__))
lute, neoc, peer = map(os.path.abspath, sys.argv[1:4])
runs = int(sys.argv[4]) if len(sys.argv) > 4 else 9
RUNTIMES = {"Lute": [lute], "neoc": [neoc, "-A"]}
times = {}
def add(name, runtime, value): times.setdefault(name, {}).setdefault(runtime, []).append(float(value))
answers = subprocess.Popen([peer, "serve"], stdout=subprocess.PIPE, text=True)
os.environ["PEER"] = answers.stdout.readline().strip()
def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0)); return s.getsockname()[1]
for run in range(runs):
    order = list(RUNTIMES.items())
    if run % 2: order.reverse()
    for part in ("empty", "files", "programs", "tasks", "client", "sockets", "server"):
        for name, command in order:
            with tempfile.TemporaryDirectory() as folder:
                for file in os.listdir(here):
                    if file.endswith(".luau"): shutil.copy(os.path.join(here, file), folder)
                if part == "server":
                    port = free_port()
                    program = subprocess.Popen([*command, "server.luau"], cwd=folder, env={**os.environ, "PORT": str(port)}, stdout=subprocess.DEVNULL)
                    for _ in range(200):
                        with socket.socket() as s:
                            if s.connect_ex(("127.0.0.1", port)) == 0: break
                        time.sleep(0.02)
                    for kind, text in (("http", "answer {} HTTP requests on {} connection(s)"), ("ws", "send back {} WebSocket messages on {} connection(s)")):
                        for connections, count in ((1, 5000), (16, 1000)):
                            took = subprocess.run([peer, kind, str(port), str(connections), str(count)], capture_output=True, text=True, timeout=60, check=True).stdout
                            add("server: " + text.format(f"{connections * count:,}", connections), name, took)
                    program.kill(); program.wait()
                    continue
                start = time.perf_counter()
                output = subprocess.run([*command, part + ".luau"], cwd=folder, capture_output=True, text=True, timeout=120, check=True).stdout
                if part == "empty": add("start and end an empty script", name, (time.perf_counter() - start) * 1000)
                for line in output.splitlines():
                    what, took = line.split("\t"); add(f"{part}: {what}", name, took)
answers.kill()
print("| What | Lute 1.0.0, ms | neoc, ms | neoc / Lute |\n| --- | ---: | ---: | ---: |")
for what, both in times.items():
    a, b = (statistics.median(both.get(name, [float("nan")])) for name in RUNTIMES)
    print(f"| {what} | {a:.1f} | {b:.1f} | {b / a:.2f} |")
