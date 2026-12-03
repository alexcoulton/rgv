#!/usr/bin/env python3
"""Measures what one view costs RGV to load: peak memory and time to settle.

    measure.py BINARY BAM REFERENCE LOCUS [CACHE_MIB] [RUNS]

Starts BINARY on BAM at a place with nothing in it, then goes to LOCUS and waits for the view
to settle, sampling the process's resident memory throughout. Prints one line per run. The
control client (`rgv-mcp`) is taken from the same target directory as BINARY.
"""
import json, os, re, subprocess, sys, tempfile, threading, time

binary, bam, reference, locus = sys.argv[1:5]
cache_mib = int(sys.argv[5]) if len(sys.argv) > 5 else 512
runs = int(sys.argv[6]) if len(sys.argv) > 6 else 3
mcp = os.path.join(os.path.dirname(os.path.abspath(binary)), "rgv-mcp")
if not os.path.exists(mcp):
    mcp = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(binary))), "debug", "rgv-mcp")
port = 60171
contig = locus.split(":")[0]


def call(work, commands, tool="rgv_execute_batch"):
    """One call through the control service; returns its JSON result."""
    proc = subprocess.Popen(
        [mcp, "--control-url", f"http://127.0.0.1:{port}", "--control-secret-file",
         f"{work}/secret", "--control-root", work],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)

    def send(message):
        proc.stdin.write(json.dumps(message) + "\n")
        proc.stdin.flush()

    def receive(want):
        while True:
            line = proc.stdout.readline()
            if not line:
                raise RuntimeError("the control client closed")
            message = json.loads(line)
            if message.get("id") == want:
                return message

    send({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-03-26", "capabilities": {},
        "clientInfo": {"name": "measure", "version": "0"}}})
    receive(1)
    send({"jsonrpc": "2.0", "method": "notifications/initialized"})
    send({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
        "name": tool,
        "arguments": {"commands": commands} if tool == "rgv_execute_batch" else {}}})
    result = receive(2)
    proc.kill()
    return result


def resident_mib(pid):
    out = subprocess.run(["ps", "-o", "rss=", "-p", str(pid)], capture_output=True, text=True).stdout
    return int(out.strip() or 0) / 1024


for run in range(runs):
    with tempfile.TemporaryDirectory() as work:
        settings = f"{work}/settings.json"
        json.dump({"cache_budget_mib": cache_mib}, open(settings, "w"))
        with open(f"{work}/secret", "w") as secret:
            secret.write(os.urandom(32).hex() + "\n")
        os.chmod(f"{work}/secret", 0o600)
        app = subprocess.Popen(
            [binary, "--bam", bam, "--reference", reference, "--locus", f"{contig}:1-200",
             "--control-port", str(port), "--control-secret-file", f"{work}/secret",
             "--control-root", work, "--settings-path", settings],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            for _ in range(120):
                time.sleep(0.5)
                if app.poll() is None:
                    try:
                        if "result" in call(work, None, tool="rgv_get_workspace"):
                            time.sleep(3.0)
                            break
                    except Exception as error:
                        if os.environ.get("MEASURE_DEBUG"):
                            print("waiting:", error, file=sys.stderr, flush=True)
            else:
                raise RuntimeError("RGV did not start")
            # Start-up work (the genome, its genes) is left to finish, so that what is measured
            # is the view's own cost: wait until memory holds still for two seconds.
            idle = resident_mib(app.pid)
            for _ in range(30):
                time.sleep(2.0)
                now = resident_mib(app.pid)
                if abs(now - idle) < 2.0:
                    break
                idle = now
            peak = [idle]
            stop = threading.Event()

            def sample():
                while not stop.is_set():
                    peak[0] = max(peak[0], resident_mib(app.pid))
                    time.sleep(0.1)

            sampler = threading.Thread(target=sample)
            sampler.start()
            started = time.time()
            went = call(work, [
                {"command": "set_option", "scope": {"scope": "workspace"}, "key": "locus_box", "value": locus},
            ])
            if os.environ.get("MEASURE_DEBUG"):
                print("navigation:", json.dumps(went)[:600], file=sys.stderr, flush=True)
            # Done once the workspace is at the view and reports the same number of reads (or
            # that there are too many) three times running. Its own "settled" flag is not
            # used: a window that is not being drawn does not finish its navigation.
            outcome, agreed, settled, last = "", 0, None, None
            while time.time() - started < 600:
                result = call(work, None, tool="rgv_get_workspace")
                text = json.dumps(result["result"].get("structuredContent", {}))
                number = lambda key: int((re.search('"%s": *([0-9]+)' % key, text) or [0, 0])[1])
                shown = number("complete_read_records")
                refused = "Too many reads" in text
                at_view = ('"locus": "%s"' % locus) in text
                state = ("refused" if refused else shown) if at_view and (shown or refused) else None
                if state is not None and state == last:
                    agreed += 1
                    if agreed == 2:
                        outcome = "refused" if refused else f"{shown} reads held"
                        break
                else:
                    agreed = 0
                    settled = time.time() - started if state is not None else None
                if os.environ.get("MEASURE_DEBUG"):
                    print("state:", state, "at view:", at_view, file=sys.stderr, flush=True)
                    facts = re.findall('"(?:[a-z_]*read[a-z_]*|source_readiness|locus)": *[^,]*', text)
                    print("  ", sorted(set(facts))[:40], file=sys.stderr, flush=True)
                last = state
                time.sleep(0.2)
            settled = settled if settled is not None else float("nan")
            time.sleep(1.0)
            stop.set()
            sampler.join()
            after = resident_mib(app.pid)
            print(f"{locus}\tcache {cache_mib} MiB\t{outcome or 'did not settle'}\tsettled {settled:6.2f} s\t"
                  f"idle {idle:6.0f} MiB\tpeak {peak[0]:6.0f} MiB\tafter {after:6.0f} MiB", flush=True)
        finally:
            app.kill()
            app.wait()
