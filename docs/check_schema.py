"""Compare what the status line reads from Claude Code with what was last checked.

Takes the `statusLine` input from the official docs, descriptions included, because a
field can change meaning and keep its name. Then starts the installed `claude` for a few
seconds, without sending a prompt, to catch fields it sends that the docs leave out.
The account section reads a file outside that payload, so it also checks where `claude`
looks for the login, with made-up logins in throwaway config directories.
Prints what changed since docs/claude-code-payloads.txt, and exits 1 when anything
did. It then checks that this machine's login has the fields src/account.rs reads,
without printing them.

Once the renderer and README handle the changes, `--update` records this version
as checked, in the snapshot and in README § Input format:

    python3 docs/check_schema.py [path/to/claude] [--update]

Needs network access for the docs, and Linux or macOS. The docs describe the latest
release, so update Claude Code first.
"""
import concurrent.futures, difflib, fcntl, json, os, pathlib, pty, re, select, shlex, shutil
import signal, struct, subprocess, sys, tempfile, termios, time, urllib.request

repo = pathlib.Path(__file__).resolve().parent.parent
snapshot = repo / "docs" / "claude-code-payloads.txt"
readme = repo / "README.md"
DOCS = "https://code.claude.com/docs/en/statusline.md"
STARTUP_SECS = 45


def fail(message):
    sys.exit(f"check_schema: {message}")


def documented_input():
    """The docs section on the input: a table of fields, a sample payload, and notes."""
    request = urllib.request.Request(DOCS, headers={"User-Agent": "check_schema"})
    try:
        with urllib.request.urlopen(request, timeout=20) as response:
            page = response.read().decode()
    except OSError as error:
        fail(f"can't fetch {DOCS}: {error}")
    section = re.search(r"^## Available data\n.*?(?=^## )", page, re.M | re.S)
    if not section:
        fail(f"{DOCS} has no 'Available data' section any more")
    return "\n".join(line.rstrip() for line in section[0].strip().splitlines())


def sample_payload(section):
    """The sample payload in that section, which sits in a block quote."""
    text = re.sub(r"^> ?", "", section, flags=re.M)
    for block in re.findall(r"^```json[^\n]*\n(.*?)^```", text, re.M | re.S):
        try:
            payload = json.loads(block)
        except ValueError:
            continue
        if isinstance(payload, dict) and "workspace" in payload:
            return payload
    fail(f"{DOCS} has no sample payload any more")


def field_types(value, path=""):
    """Every field by dotted path, with its JSON type."""
    fields = {}
    for key, item in value.items():
        name = f"{path}{key}"
        kind = {dict: "object", list: "array", str: "string", bool: "boolean",
                int: "number", float: "number", type(None): "null"}[type(item)]
        fields[name] = kind
        if isinstance(item, dict):
            fields |= field_types(item, f"{name}.")
    return fields


def captured_payload(claude):
    """What `claude` pipes to a status line command at startup, before any prompt."""
    with tempfile.TemporaryDirectory() as scratch:
        out = pathlib.Path(scratch, "payload.json")
        part = pathlib.Path(scratch, "payload.part")
        command = f"cat > {shlex.quote(str(part))} && mv {shlex.quote(str(part))} {shlex.quote(str(out))}"
        settings = json.dumps({"statusLine": {"type": "command", "command": command}})
        pid, terminal = pty.fork()
        if pid == 0:
            try:
                os.chdir(repo)  # already trusted, so no dialog holds the status line back
                os.execv(claude, [str(claude), "--settings", settings])
            finally:
                os._exit(127)
        try:
            fcntl.ioctl(terminal, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 160, 0, 0))
            deadline = time.monotonic() + STARTUP_SECS
            while not out.exists() and time.monotonic() < deadline:
                # Drain the screen, or claude blocks writing to it
                if select.select([terminal], [], [], 0.1)[0]:
                    try:
                        if not os.read(terminal, 65536):
                            break
                    except OSError:
                        break
            if not out.exists():
                fail(f"claude sent no status line input within {STARTUP_SECS}s;"
                     f" start it once in {repo} and accept the trust dialog")
            return json.loads(out.read_text())
        finally:
            try:
                os.kill(pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            os.close(terminal)
            os.waitpid(pid, 0)


def undocumented(section, payload):
    """One line per field sent that the docs leave out or give another type."""
    documented = field_types(sample_payload(section))
    named = set(re.findall(r"`([\w.]+)`", section))
    lines = []
    for name, kind in field_types(payload).items():
        expected = documented.get(name)
        if expected is None:
            if name not in named:
                lines.append(f"{name}: {kind}, not in the docs\n")
        elif "null" not in (kind, expected) and kind != expected:
            lines.append(f"{name}: {kind}, but {expected} in the docs\n")
    return "".join(sorted(lines)) or "none\n"


# Where src/account.rs looks for the login: each case puts a made-up one in every file,
# and expects `claude auth status` to report the one from the first file
CUSTOM_OAUTH = {"CLAUDE_CODE_CUSTOM_OAUTH_URL": "https://claude.fedstart.com"}
ACCOUNT_LOOKUPS = [
    ("config file: .claude.json in $CLAUDE_CONFIG_DIR", True, {}, [".claude.json"]),
    ("config file: .claude.json in the home directory without it", False, {},
     [".claude.json"]),
    ("legacy config file: .config.json in the config directory, read first", True, {},
     [".config.json", ".claude.json"]),
    ("suffix: -custom-oauth when CLAUDE_CODE_CUSTOM_OAUTH_URL is set", True, CUSTOM_OAUTH,
     [".claude-custom-oauth.json", ".claude.json"]),
]
ACCOUNT_FIELDS = ("emailAddress", "organizationName")


def account_lookup(claude, use_config_dir, extra_env, files):
    """Whether `claude` reports the email and organization stored in the first of `files`."""
    with tempfile.TemporaryDirectory() as scratch:
        home = pathlib.Path(scratch)
        config = home / "config" if use_config_dir else home / ".claude"
        config.mkdir()
        for name in files:
            path = (config if use_config_dir else home) / name
            path.write_text(json.dumps({"oauthAccount": {
                "emailAddress": f"{name}@example.com", "organizationName": f"Org {name}",
                "accountUuid": "account", "organizationUuid": "organization"}}))
        # A login that never needs a refresh, so nothing goes over the network
        token = json.dumps({"claudeAiOauth": {
            "accessToken": "fake", "refreshToken": "fake", "expiresAt": 4102444800000,
            "scopes": ["user:inference", "user:profile"], "subscriptionType": "max"}})
        for name in (".credentials.json", ".credentials-custom-oauth.json"):
            (config / name).write_text(token)
        env = {"HOME": str(home), "PATH": os.environ.get("PATH", ""),
               "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1", **extra_env}
        if use_config_dir:
            env["CLAUDE_CONFIG_DIR"] = str(config)
        try:
            status = json.loads(subprocess.run(
                [str(claude), "auth", "status", "--json"], env=env, cwd=home,
                stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=30).stdout)
        except (ValueError, subprocess.TimeoutExpired):
            return False
        return (status.get("email"), status.get("orgName")) == (
            f"{files[0]}@example.com", f"Org {files[0]}")


def account_lookups(claude):
    """One line per lookup, saying whether `claude` still finds the login there."""
    with concurrent.futures.ThreadPoolExecutor() as pool:
        results = pool.map(lambda case: account_lookup(claude, *case[1:]), ACCOUNT_LOOKUPS)
        return "".join(f"{'found' if found else 'MISSING':<8} {case[0]}\n"
                       for case, found in zip(ACCOUNT_LOOKUPS, results))


def local_login():
    """None when this machine's login has the fields the account section reads, else why not.

    Finds the config file the way src/account.rs does. Never prints what the fields hold.
    """
    env = lambda name: os.environ.get(name) or ""
    config_dir, home = env("CLAUDE_CONFIG_DIR"), env("HOME")
    suffix = "-custom-oauth" if env("CLAUDE_CODE_CUSTOM_OAUTH_URL") else ""
    for path in (pathlib.Path(config_dir or pathlib.Path(home, ".claude"), ".config.json"),
                 pathlib.Path(config_dir or home, f".claude{suffix}.json")):
        try:
            text = path.read_text()
        except OSError:
            continue
        if text.strip():
            break
    else:
        print("Account: skipped, no Claude Code config found.")
        return None
    try:
        account = json.loads(text).get("oauthAccount")
    except (ValueError, AttributeError):
        return f"{path} is not a JSON object"
    if account is None:
        print(f"Account: skipped, {path} holds no login.")
        return None
    if not isinstance(account, dict):
        return f"oauthAccount in {path} is not an object"
    missing = [key for key in ACCOUNT_FIELDS if not isinstance(account.get(key), str)]
    if missing:
        return f"oauthAccount in {path} has no string {' or '.join(missing)}"
    print(f"Account: the login in {path} has {' and '.join(ACCOUNT_FIELDS)}.")
    return None


args = [arg for arg in sys.argv[1:] if arg != "--update"]
update = "--update" in sys.argv[1:]
claude = args[0] if args else shutil.which("claude")
if not claude:
    fail("claude is not on PATH; pass the path to its binary")
claude = pathlib.Path(claude).resolve()
version = subprocess.run([str(claude), "--version"], capture_output=True, text=True,
                         check=True).stdout.split()[0]

section = documented_input()
body = (f"## statusLine: input as documented at {DOCS}\n\n{section}\n"
        "\n## statusLine: differences in what claude sends at startup\n"
        + undocumented(section, captured_payload(claude))
        + "\n## account: where Claude Code keeps the login src/account.rs reads\n"
        + account_lookups(claude))

header = (f"# Payload Claude Code sends the status line command, and where it keeps the login,\n"
          f"# last checked against {version}.\n"
          "# Written by docs/check_schema.py --update; run it without to see what changed.\n")
checked_version, checked_body = "none", ""
if snapshot.exists():
    old_header, _, checked_body = snapshot.read_text().partition("\n\n")
    found = re.search(r"last checked against (\d+(?:\.\d+)+)", old_header)
    checked_version = found.group(1) if found else "unknown"

changed = body != checked_body
if changed:
    sys.stdout.writelines(difflib.unified_diff(
        checked_body.splitlines(keepends=True), body.splitlines(keepends=True),
        f"checked ({checked_version})", f"installed ({version})"))
else:
    print(f"The payload and the login lookup are unchanged from {checked_version} to {version}.")

login_problem = local_login()
if login_problem:
    print(f"\nAccount: {login_problem}. The account section hides itself until"
          " src/account.rs reads the new layout.")
    if update:
        fail("not recording this version while the account section can't read the login")
    sys.exit(1)

if update:
    snapshot.write_text(header + "\n" + body)
    text, count = re.subn(r"(last checked against Claude Code \*\*v)[\d.]+(\*\*)",
                          rf"\g<1>{version}\g<2>", readme.read_text())
    if count != 1:
        fail("README.md no longer says which version the schema was last checked against")
    readme.write_text(text)
    print(f"Recorded {version} as checked, in {snapshot.relative_to(repo)} and README.md.")
elif changed:
    print("\nOnce the renderer and README.md handle these changes, rerun with --update.")
    sys.exit(1)
