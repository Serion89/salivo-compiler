# SPDX-License-Identifier: FSL-1.1-ALv2
"""Stage 36.4 verification: unified database connection pooling (PostgreSQL, MySQL, SQLite) and the
Stage 3 optimizer passes (SCCP, GVN, LICM). Runs the real programs in tests/stage36_4 against real
servers in Docker and writes STAGE_36_4_VERIFICATION_REPORT.json.
Usage: python scripts/stage36_4.py [--keep-containers] [--skip-bootstrap]
"""
import glob, hashlib, json, os, re, subprocess, sys, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EXE = ".exe" if os.name == "nt" else ""
T = os.path.join(ROOT, "tests", "stage36_4")
BUILD = os.path.join(T, "build")
SF = os.path.join(ROOT, "target", "release", "sf" + EXE)
C2 = os.path.join(ROOT, "target", "bootstrap", "salivoc_gen2" + EXE)
# Windows reserves changing port ranges (netsh int ipv4 show excludedportrange tcp); pick others when a container cannot start
PG_PORT, MY_PORT = os.environ.get("SALIVO_TEST_PG_PORT", "55432"), os.environ.get("SALIVO_TEST_MY_PORT", "53306")
PG = "postgres://salivo:pg_s3cret@127.0.0.1:%s/salivo" % PG_PORT
MY = "mysql://salivo:my_s3cret@127.0.0.1:%s/salivo" % MY_PORT
os.environ.setdefault("SALIVO_MEM_LIMIT_GB", "8")


def run(cmd, env=None, timeout=600, cwd=ROOT):
    e = dict(os.environ)
    e.update(env or {})
    p = subprocess.run(cmd, cwd=cwd, env=e, capture_output=True, timeout=timeout)
    return p.returncode, p.stdout.decode("utf-8", "replace").replace("\r\n", "\n"), p.stderr.decode("utf-8", "replace").replace("\r\n", "\n")


def docker(*args, timeout=300):
    return run(["docker"] + list(args), timeout=timeout)


def build(name):
    os.makedirs(BUILD, exist_ok=True)
    out = os.path.join(BUILD, name + EXE)
    rc, o, e = run([C2], env={"SALIVO_SOURCE_FILE": os.path.join(T, name + ".sal"), "SALIVO_BOOTSTRAP_OUTPUT": out,
                               "SALIVO_STAGE3_DIR": os.path.join(ROOT, "compiler", "stage3"), "SALIVO_STD_DIR": os.path.join(ROOT, "std")})
    return out if rc == 0 and os.path.exists(out) else None


def exe(path, env=None, timeout=180):
    rc, o, e = run([path], env=env, timeout=timeout)
    return rc, o, e


def gate(ok, evidence):
    return {"pass": bool(ok), "evidence": evidence}


# Every source this stage's evidence depends on: one fingerprint for one exact source state
SOURCES = ["crates/salivo_backend/src/salivo_db_runtime.c", "crates/salivo_backend/src/salivo_db_abi.def", "std/db.sal",
           "tests/stage36_4/*", "compiler/stage3/**/*.sal", "scripts/stage36_4.py"]


def source_fingerprint():
    files = sorted({p for g in SOURCES for p in glob.glob(os.path.join(ROOT, g), recursive=True) if os.path.isfile(p)})
    h = hashlib.sha256()
    for p in files:
        h.update(os.path.relpath(p, ROOT).replace(os.sep, "/").encode() + b"\0" + hashlib.sha256(open(p, "rb").read()).digest())
    return h.hexdigest(), len(files)


def start_servers():
    rc, _, _ = docker("info", timeout=30)
    if rc != 0:
        return False, "docker engine not running"
    docker("rm", "-f", "salivo-pg", "salivo-mysql")
    docker("run", "-d", "--name", "salivo-pg", "-e", "POSTGRES_PASSWORD=pg_s3cret", "-e", "POSTGRES_USER=salivo",
           "-e", "POSTGRES_DB=salivo", "-p", PG_PORT + ":5432", "postgres:16-alpine")
    docker("run", "-d", "--name", "salivo-mysql", "-e", "MYSQL_ROOT_PASSWORD=root_s3cret", "-e", "MYSQL_DATABASE=salivo",
           "-e", "MYSQL_USER=salivo", "-e", "MYSQL_PASSWORD=my_s3cret", "-p", MY_PORT + ":3306", "mysql:8.4", "--mysql-native-password=ON")
    # Ready over TCP only: each image first runs a temporary init server on the local socket with
    # networking off, so a socket ping can succeed before the real server starts (setup made then is lost)
    for _ in range(90):
        if docker("exec", "salivo-pg", "pg_isready", "-h", "127.0.0.1", "-U", "salivo")[0] == 0:
            break
        time.sleep(2)
    for _ in range(120):
        if docker("exec", "salivo-mysql", "mysqladmin", "-h127.0.0.1", "--protocol=TCP", "-uroot", "-proot_s3cret", "ping")[0] == 0:
            break
        time.sleep(2)
    # Extra users for each authentication method
    psql = ["exec", "salivo-pg", "psql", "-U", "salivo", "-d", "salivo", "-c"]
    docker(*psql, "SET password_encryption='md5'; DROP ROLE IF EXISTS md5user; CREATE ROLE md5user LOGIN PASSWORD 'md5pw';")
    docker(*psql, "DROP ROLE IF EXISTS clearuser; CREATE ROLE clearuser LOGIN PASSWORD 'clearpw';")
    docker("exec", "salivo-pg", "sh", "-c",
           "f=/var/lib/postgresql/data/pg_hba.conf; printf 'host all md5user all md5\\nhost all clearuser all password\\n' | cat - $f > /tmp/h && cp /tmp/h $f")
    docker(*psql, "SELECT pg_reload_conf();")
    my = ["exec", "salivo-mysql", "mysql", "-uroot", "-proot_s3cret", "-e"]
    docker(*my, "DROP USER IF EXISTS 'nativeuser'@'%'; CREATE USER 'nativeuser'@'%' IDENTIFIED WITH mysql_native_password BY 'nativepw'; GRANT ALL ON salivo.* TO 'nativeuser'@'%'; FLUSH PRIVILEGES;")
    return True, "postgres:16-alpine and mysql:8.4 containers"


def main():
    keep = "--keep-containers" in sys.argv
    t0 = time.time()
    results = {}
    boot = {"ran": False}
    if "--skip-bootstrap" not in sys.argv:
        rc, out, _ = run([SF, "bootstrap", "--verify"], timeout=1800)
        gens = dict(re.findall(r"Gen ([23]): \S+\s+Size: \d+\s+bytes \| SHA: ([0-9A-F]+)", out))
        boot = {"ran": True, "frozen": "VERIFIED COMPLETE" in out, "c2": gens.get("2"), "c3": gens.get("3"), "c2_equals_c3": bool(gens) and gens.get("2") == gens.get("3")}

    # Stage 3 reuses runtime objects that exist; stale ones would test old runtime sources
    for o in glob.glob(os.path.join(ROOT, "target", "stage3_*.o")):
        os.remove(o)
    bins = {n: build(n) for n in ["db_sqlite", "db_basic", "db_pool", "db_async", "db_auth", "db_stream", "opt_passes", "dropchk"]}
    results["built"] = {k: v is not None for k, v in bins.items()}
    servers, server_note = start_servers()

    # Native runtime suite (tests/stage36_4/db_runtime_regress.c): one "GATE <area> PASS|FAIL" line per
    # area and database; live areas run on SQLite and, with servers, on PostgreSQL and MySQL too
    regress_exe = os.path.join(ROOT, "target", "stage36_4_db_regress" + EXE)
    src = os.path.join(ROOT, "crates/salivo_backend/src")
    rc, out, err = run(["clang", "-O1", "-w", "-I", src, os.path.join(T, "db_runtime_regress.c"), os.path.join(src, "sqlite3.c"),
                        "-o", regress_exe] + (["-lws2_32", "-lbcrypt"] if os.name == "nt" else ["-lpthread", "-ldl", "-lm"]), timeout=900)
    regress = {"built": rc == 0, "gates": {}, "output": (out + err)[-3000:]}
    if rc == 0:
        rc, out, err = run([regress_exe], env={"SALIVO_DB_URLS": PG + ";" + MY} if servers else None, timeout=900)
        for name, verdict in re.findall(r"^GATE (\w+) (PASS|FAIL)$", out, re.M):
            regress["gates"].setdefault(name, []).append(verdict)
        regress.update(exit=rc, output=out[-6000:])
    live_dbs = 3 if servers else 1

    def suite(*areas, live=True):
        """All runs of the areas passed, on every database (fail closed: servers are required)"""
        want = live_dbs if live else 1
        runs = [regress["gates"].get(a, []) for a in areas]
        return servers and regress.get("exit") == 0 and all(len(r) == want and set(r) == {"PASS"} for r in runs)

    stream_want = ["streamed 100000", "early drop 1 7", "bound 1 it's", "timeout -15 1", "cancelled -14 -14 1",
                   "acquire cancelled -14", "expiry 0 -7", "shutdown -4"]
    stream = {}
    for label, url in [("sqlite", "sqlite::memory:"), ("postgres", PG), ("mysql", MY)]:
        if (label != "sqlite" and not servers) or not bins["db_stream"]:
            stream[label] = {"ok": False}
            continue
        rc, out, err = exe(bins["db_stream"], {"SALIVO_DB_URL": url}, timeout=300)
        missing = [x for x in stream_want if x not in out.splitlines()]
        stream[label] = {"ok": rc == 0 and not missing, "missing": missing}

    expect_basic = ["conn true", "create true", "insert true 1 ", "insert2 1", "rows 2x4 name", "nulls true false", "score 43",
                    "bad false true", "still usable 2", "txn true true", "delete 1", "rollback true false", "kept 2", "escape 1 true 18"]
    basic = {}
    for label, url in [("sqlite", "sqlite::memory:"), ("postgres", PG), ("mysql", MY)]:
        if label != "sqlite" and not servers:
            basic[label] = {"ok": False, "reason": server_note}
            continue
        rc, out, err = exe(bins["db_basic"], {"SALIVO_DB_URL": url}) if bins["db_basic"] else (1, "", "not built")
        lines = out.splitlines()
        missing = [x for x in expect_basic if x not in lines]
        basic[label] = {"ok": rc == 0 and not missing, "missing": missing}

    pool = {}
    for label, url, bad in [("postgres", PG, PG.replace("pg_s3cret", "wrong")), ("mysql", MY, MY.replace("my_s3cret", "wrong"))]:
        if not servers or not bins["db_pool"]:
            pool[label] = {"ok": False}
            continue
        rc, out, err = exe(bins["db_pool"], {"SALIVO_DB_URL": url, "SALIVO_DB_BADURL": bad}, timeout=300)
        lines = out.splitlines()
        want = ["badauth false true", "setup 0", "timeouts 1", "abandoned-in-txn true", "after-drop 0 rollbacks 1",
                "threads 150 counter 150 open<=max true", "killed true", "recovered 150 broken+ true"]
        missing = [x for x in want if x not in lines]
        pool[label] = {"ok": rc == 0 and not missing, "missing": missing}

    asyncr = {}
    for label, url in [("postgres", PG), ("mysql", MY)]:
        if not servers or not bins["db_async"]:
            asyncr[label] = {"ok": False}
            continue
        rc, out, err = exe(bins["db_async"], {"SALIVO_DB_URL": url})
        m = re.search(r"timer done before query true \((\d+) ms\)", out)
        asyncr[label] = {"ok": rc == 0 and "slow result 7" in out and m is not None and "query took true" in out, "timer_ms": int(m.group(1)) if m else None}

    auth = {}
    if servers and bins["db_auth"]:
        cases = [("postgres_scram", PG, "postgres auth: scram-sha-256"),
                 ("postgres_md5", PG.replace("salivo:pg_s3cret", "md5user:md5pw"), "postgres auth: md5"),
                 ("postgres_cleartext", PG.replace("salivo:pg_s3cret", "clearuser:clearpw"), "postgres auth: cleartext"),
                 ("mysql_caching_sha2_full", MY, "mysql auth: caching_sha2 full (RSA-OAEP)"),
                 ("mysql_caching_sha2_fast", MY, "mysql auth: caching_sha2 fast"),
                 ("mysql_native", MY.replace("salivo:my_s3cret", "nativeuser:nativepw"), "mysql auth: native")]
        docker("exec", "salivo-mysql", "mysql", "-uroot", "-proot_s3cret", "-e", "FLUSH PRIVILEGES;")
        for name, url, trace in cases:
            rc, out, err = exe(bins["db_auth"], {"SALIVO_DB_URL": url, "SALIVO_DB_TRACE": "1"})
            auth[name] = {"ok": rc == 0 and "auth ok 42" in out and trace in err, "trace": [l for l in err.splitlines() if "auth" in l]}
        for name, url in [("postgres_wrong_password", PG.replace("pg_s3cret", "nope")), ("mysql_wrong_password", MY.replace("my_s3cret", "nope"))]:
            rc, out, err = exe(bins["db_auth"], {"SALIVO_DB_URL": url})
            auth[name] = {"ok": rc != 0 and "auth failed" in out}

    sqlite_rc, sqlite_out, _ = exe(bins["db_sqlite"]) if bins["db_sqlite"] else (1, "", "")
    drop_rc, drop_out, _ = exe(bins["dropchk"]) if bins["dropchk"] else (1, "", "")
    opt = {}
    for passes in ["sccp,gvn,licm", "none"]:
        out_exe = os.path.join(BUILD, "opt_" + passes.replace(",", "_") + EXE)
        rc, o, e = run([C2], env={"SALIVO_SOURCE_FILE": os.path.join(T, "opt_passes.sal"), "SALIVO_BOOTSTRAP_OUTPUT": out_exe,
                                   "SALIVO_STAGE3_DIR": os.path.join(ROOT, "compiler", "stage3"), "SALIVO_STD_DIR": os.path.join(ROOT, "std"),
                                   "SALIVO_OPT_STATS": "1", "SALIVO_OPT_PASSES": passes})
        m = re.search(r"sccp branches folded=(\d+) gvn values reused=(\d+) licm hoisted=(\d+)", o)
        r2, out2, _ = exe(out_exe) if os.path.exists(out_exe) else (1, "", "")
        opt[passes] = {"stats": [int(x) for x in m.groups()] if m else None, "output": out2.strip().splitlines()}
    opt_all, opt_none = opt["sccp,gvn,licm"], opt["none"]

    if servers and not keep:
        docker("rm", "-f", "salivo-pg", "salivo-mysql")

    all_ok = lambda d: bool(d) and all(v.get("ok") for v in d.values())
    g = {
        "G36.4.1": gate(basic["sqlite"]["ok"] and sqlite_rc == 0, "one API over SQLite: DDL, bound inserts, NULLs, errors, transactions"),
        "G36.4.2": gate(basic["postgres"]["ok"], "native PostgreSQL wire protocol 3.0 driver against postgres:16"),
        "G36.4.3": gate(basic["mysql"]["ok"], "native MySQL protocol 10 driver against mysql:8.4"),
        "G36.4.4": gate(auth.get("postgres_scram", {}).get("ok") and auth.get("postgres_md5", {}).get("ok") and auth.get("postgres_cleartext", {}).get("ok"),
                        "PostgreSQL SCRAM-SHA-256 (server signature verified), MD5 and cleartext"),
        "G36.4.5": gate(auth.get("mysql_caching_sha2_full", {}).get("ok") and auth.get("mysql_caching_sha2_fast", {}).get("ok") and auth.get("mysql_native", {}).get("ok"),
                        "MySQL caching_sha2_password full (RSA-OAEP over plain TCP) and fast paths, mysql_native_password"),
        "G36.4.6": gate(auth.get("postgres_wrong_password", {}).get("ok") and auth.get("mysql_wrong_password", {}).get("ok"), "wrong credentials fail pool open"),
        "G36.4.7": gate(all(basic[k]["ok"] for k in basic), "quotes and backslashes in bound values round-trip as data on all three servers"),
        "G36.4.8": gate(all_ok(pool), "checkout timeout, 6 threads x 25 checkouts over 2 connections, counter exact"),
        "G36.4.9": gate(all_ok(pool), "dropping a connection with an open transaction rolls it back (rollback stat)"),
        "G36.4.10": gate(all_ok(pool), "killed backend detected by the checkout health check and replaced"),
        "G36.4.11": gate(all_ok(asyncr), "DB calls in async tasks run on the blocking pool: 100 ms timer finishes during a 1 s query on 1 worker"),
        "G36.4.12": gate("1 after 0" in drop_out and "5 after 0" in drop_out, "connections and result sets returned to the pool on scope exit (fresh-returning wrappers)"),
        "G36.4.13": gate(opt_all["stats"] and opt_all["stats"][0] > 0, "SCCP folds a constant branch and removes the dead block"),
        "G36.4.14": gate(opt_all["stats"] and opt_all["stats"][1] > 0, "GVN reuses values across dominating blocks (parameters, pure ops)"),
        "G36.4.15": gate(opt_all["stats"] and opt_all["stats"][2] > 0, "LICM hoists invariant computations to the loop preheader"),
        "G36.4.16": gate(opt_all["output"] == opt_none["output"] and len(opt_all["output"]) == 3, "optimized and unoptimized programs print the same"),
        "G36.4.17": gate(boot.get("c2_equals_c3") and boot.get("frozen"), "Stage 3 compiler optimized by the new passes still reaches C2 == C3 and freezes"),
        "G36.4.18": gate(suite("shutdown_waiters", "placeholders", live=False),
                         "dbClose fails parked waiters with -12 (50/50); ? inside comments, quotes, E'' and $$ strings is not a placeholder"),
        "G36.4.19": gate(suite("malformed_protocol", live=False),
                         "fake servers: truncated/oversized PostgreSQL messages, malformed MySQL handshake, column count, column definition and row, mid-reply disconnects, silent servers; each fails cleanly (-3/-8) within the connect timeout"),
        "G36.4.20": gate(suite("stream_bounded", "stream_close"),
                         "row streams: 300k rows in order with < 8 MiB growth (buffered control grows ~47 MiB); a lease with an open stream refuses statements; early close and release end the stream (server-side cancel) and the connection is reused"),
        "G36.4.21": gate(suite("query_timeout"), "query timeout cancels the statement on the server (-15) within 2.5 s and the connection stays usable"),
        "G36.4.22": gate(suite("query_cancel", "acquire_cancel"),
                         "cancellation tokens: a running query, a running stream and a parked checkout stop with -14 from another thread; a cancelled token stops the next statement"),
        "G36.4.23": gate(suite("expiry"), "idle timeout closes idle connections without a checkout (background sweep); max lifetime closes on release; invalid limits rejected"),
        "G36.4.24": gate(suite("shutdown_timeout"),
                         "dbCloseWait: -4 after the timeout with a lease out, the running statement cancelled, its next statement refused, checkouts -12; 0 when drained"),
        "G36.4.25": gate(servers and all_ok(stream), "std.db streams, timeouts, tokens, expiry and dbCloseWait from Salivo on SQLite, PostgreSQL and MySQL"),
    }
    # Contract items with no implementation: the verdict cannot be VERIFIED COMPLETE while any remain
    open_items = []
    fails = [k for k, v in g.items() if not v["pass"]]
    verdict = "VERIFIED COMPLETE" if not fails and not open_items else "FUNCTIONAL BUT REQUIRES FIXES" if not fails else ("FUNCTIONAL BUT REQUIRES FIXES" if len(fails) <= 3 else "NOT READY")
    rev = run(["git", "rev-parse", "HEAD"])[1].strip()
    fingerprint, nfiles = source_fingerprint()
    if run(["git", "diff", "--quiet", "HEAD", "--", "crates", "compiler", "std", "scripts", "tests"])[0] != 0:
        rev += "-dirty"  # the evidence describes uncommitted sources; commit and re-run before citing it
    rt = open(os.path.join(ROOT, "crates/salivo_backend/src/salivo_db_runtime.c"), "rb").read()
    abi = open(os.path.join(ROOT, "crates/salivo_backend/src/salivo_db_abi.def"), "rb").read()
    report = {
        "stage": "36.4", "name": "Unified Database Connection Pooling & Stage 3 Optimizer Passes", "version": "36.4.0",
        "timestamp": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "git_revision": rev, "elapsed_s": round(time.time() - t0, 1),
        "source_fingerprint": fingerprint, "source_files": nfiles,
        "servers": server_note, "abi_version": int(re.search(rb"@abi_version (\d+)", abi).group(1)), "abi_fingerprint": hashlib.sha256(abi).hexdigest(),
        "runtime_sha256": hashlib.sha256(rt).hexdigest(),
        "results": {"built": results["built"], "regress": regress, "stream": stream, "basic": basic, "pool": pool, "async": asyncr, "auth": auth, "optimizer": opt},
        "self_hosting": boot, "gates": g, "failed_gates": fails, "open_contract_items": open_items, "final_verdict": verdict,
    }
    with open(os.path.join(ROOT, "STAGE_36_4_VERIFICATION_REPORT.json"), "w", encoding="utf-8", newline="\n") as f:
        json.dump(report, f, indent=2)
        f.write("\n")
    print("STAGE_36_4_VERIFICATION_REPORT.json: %s%s" % (verdict, " (failed: %s)" % ", ".join(fails) if fails else ""))


if __name__ == "__main__":
    main()
