#!/usr/bin/env python3
"""Phase C spike: can two people share a ledger folder on Google Drive under `drive.file` alone?

The sync design (docs/PLAN.md, "Sync") has one person make a folder and share it, the other
open it through Google's picker, and every device append to its own log file there while
reading everyone else's. Google allows mobile apps only `drive.file`, and its docs do not say
whether picking a folder reaches the files inside it, or whether a file the app made for one
person can be read by the other person's sign-in. This script asks Google's servers directly.

Access under `drive.file` is decided per Google Cloud project, so a desktop OAuth client in the
same project as the Android client answers for both. The picker is Google's documented
desktop flow (an OAuth URL with `trigger_onepick=true`).

Usage:
    MT_SPIKE_CLIENT_FILE=~/Downloads/client_secret_....json python3 spikes/drive/spike.py

(the JSON Google offers when a "Desktop app" OAuth client is created; MT_SPIKE_CLIENT_ID and
MT_SPIKE_CLIENT_SECRET work instead.)

It walks two sign-ins (person A, then person B in a private window or another browser
profile) and prints what each could see. Tokens are kept only in memory; nothing is written
to disk. Standard library only.
"""

from __future__ import annotations

import base64
import hashlib
import http.server
import json
import os
import secrets
import ssl
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import webbrowser
from dataclasses import dataclass

AUTH_URL = "https://accounts.google.com/o/oauth2/v2/auth"
TOKEN_URL = "https://oauth2.googleapis.com/token"
DRIVE = "https://www.googleapis.com/drive/v3"
UPLOAD = "https://www.googleapis.com/upload/drive/v3"
SCOPE = "https://www.googleapis.com/auth/drive.file"
FOLDER_MIME = "application/vnd.google-apps.folder"
SIGN_IN_TIMEOUT_SECONDS = 300
HTTP_TIMEOUT_SECONDS = 30


# The python.org build of Python ships without a certificate store of its own, so a plain
# `urlopen` fails to verify Google. The Mac's own keychains hold the roots (and any company
# proxy's root), so they are loaded alongside whatever Python found.
MAC_KEYCHAINS = (
    "/System/Library/Keychains/SystemRootCertificates.keychain",
    "/Library/Keychains/System.keychain",
)


def tls_context() -> ssl.SSLContext:
    context = ssl.create_default_context()
    for keychain in MAC_KEYCHAINS:
        if not os.path.exists(keychain):
            continue
        exported = subprocess.run(
            ["/usr/bin/security", "find-certificate", "-a", "-p", keychain],
            capture_output=True, text=True, check=False,
        )
        if exported.returncode == 0 and exported.stdout.strip():
            context.load_verify_locations(cadata=exported.stdout)
    return context


TLS = tls_context()


class SpikeError(Exception):
    """A step the spike cannot go on without (sign-in refused, no client configured)."""


@dataclass
class Check:
    """One question put to Drive and what came back."""

    question: str
    passed: bool
    detail: str


@dataclass
class Session:
    """One person's signed-in token."""

    who: str
    access_token: str


# --- OAuth -------------------------------------------------------------------------------


def client_credentials() -> tuple[str, str]:
    """The desktop client's id and secret: from the JSON Google offers at creation, or env."""
    client_file = os.environ.get("MT_SPIKE_CLIENT_FILE", "").strip()
    if client_file:
        try:
            with open(os.path.expanduser(client_file), encoding="utf-8") as handle:
                installed = json.load(handle)["installed"]
            return installed["client_id"], installed["client_secret"]
        except (OSError, ValueError, KeyError) as error:
            raise SpikeError(f"could not read a desktop client from MT_SPIKE_CLIENT_FILE: {error}") from error
    client_id = os.environ.get("MT_SPIKE_CLIENT_ID", "").strip()
    client_secret = os.environ.get("MT_SPIKE_CLIENT_SECRET", "").strip()
    if not client_id or not client_secret:
        raise SpikeError("set MT_SPIKE_CLIENT_FILE to the downloaded client JSON, "
                         "or MT_SPIKE_CLIENT_ID and MT_SPIKE_CLIENT_SECRET (a Desktop app OAuth client)")
    return client_id, client_secret


def await_redirect(server: http.server.HTTPServer, state: str) -> dict[str, str]:
    """Serve the loopback redirect until Google sends the sign-in result back."""
    received: dict[str, str] = {}

    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self) -> None:  # noqa: N802 (http.server's name)
            query = urllib.parse.urlparse(self.path).query
            params = {k: v[0] for k, v in urllib.parse.parse_qs(query).items()}
            if "code" not in params and "error" not in params:
                self.send_response(404)
                self.end_headers()
                return
            received.update(params)
            self.send_response(200)
            self.send_header("Content-Type", "text/plain; charset=utf-8")
            self.end_headers()
            self.wfile.write(b"Done. You can close this tab and go back to the terminal.")

        def log_message(self, *_args: object) -> None:
            pass  # the terminal is for the spike's own output

    server.RequestHandlerClass = Handler
    server.timeout = SIGN_IN_TIMEOUT_SECONDS
    deadline = time.monotonic() + SIGN_IN_TIMEOUT_SECONDS
    while not received:
        if time.monotonic() > deadline:
            raise SpikeError("no sign-in came back within five minutes")
        server.handle_request()
    if received.get("state") != state:
        raise SpikeError("the sign-in that came back was not the one this run started")
    if "error" in received:
        raise SpikeError(f"Google refused the sign-in: {received['error']}")
    return received


def sign_in(who: str, *, picker: bool, open_browser: bool,
            only_files: list[str] | None = None) -> tuple[Session, list[str]]:
    """Sign one person in with `drive.file`, optionally through the picker.

    Returns the session and the ids picked (empty without the picker).
    """
    client_id, client_secret = client_credentials()
    server = http.server.HTTPServer(("127.0.0.1", 0), http.server.BaseHTTPRequestHandler)
    redirect_uri = f"http://127.0.0.1:{server.server_port}"
    verifier = secrets.token_urlsafe(64)
    challenge = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).rstrip(b"=").decode()
    state = secrets.token_urlsafe(16)
    params = {
        "client_id": client_id,
        "redirect_uri": redirect_uri,
        "response_type": "code",
        "scope": SCOPE,
        "state": state,
        "code_challenge": challenge,
        "code_challenge_method": "S256",
    }
    if picker:
        params |= {"trigger_onepick": "true", "allow_folder_selection": "true", "prompt": "consent"}
    if picker and only_files:
        # Show only these files and let all of them be chosen at once.
        params |= {"allow_multiple": "true", "file_ids": ",".join(only_files),
                   "allow_folder_selection": "false"}
    url = f"{AUTH_URL}?{urllib.parse.urlencode(params)}"

    print(f"\n  Open this as {who}:\n  {url}\n")
    if open_browser:
        webbrowser.open(url)
    try:
        result = await_redirect(server, state)
    finally:
        server.server_close()

    token = post_form(
        TOKEN_URL,
        {
            "client_id": client_id,
            "client_secret": client_secret,
            "code": result["code"],
            "code_verifier": verifier,
            "redirect_uri": redirect_uri,
            "grant_type": "authorization_code",
        },
    )
    granted = token.get("scope", "")
    if granted.strip() != SCOPE:
        print(f"  note: Google granted scopes {granted!r}, expected only drive.file")
    picked = [i for i in result.get("picked_file_ids", "").replace(" ", ",").split(",") if i]
    return Session(who, token["access_token"]), picked


def post_form(url: str, fields: dict[str, str]) -> dict:
    body = urllib.parse.urlencode(fields).encode()
    request = urllib.request.Request(url, data=body, method="POST")
    request.add_header("Content-Type", "application/x-www-form-urlencoded")
    try:
        with urllib.request.urlopen(request, timeout=HTTP_TIMEOUT_SECONDS, context=TLS) as response:
            return json.load(response)
    except urllib.error.HTTPError as error:
        raise SpikeError(f"token exchange failed: HTTP {error.code} {error.read().decode(errors='replace')}") from error


# --- Drive -------------------------------------------------------------------------------


class DriveRefused(Exception):
    """Drive answered with an error status; carries the status and Google's reason."""

    def __init__(self, status: int, reason: str) -> None:
        super().__init__(f"HTTP {status}: {reason}")
        self.status = status
        self.reason = reason


def drive_call(session: Session, method: str, url: str, *, body: bytes | None = None,
               content_type: str | None = None) -> bytes:
    request = urllib.request.Request(url, data=body, method=method)
    request.add_header("Authorization", f"Bearer {session.access_token}")
    if content_type:
        request.add_header("Content-Type", content_type)
    try:
        with urllib.request.urlopen(request, timeout=HTTP_TIMEOUT_SECONDS, context=TLS) as response:
            return response.read()
    except urllib.error.HTTPError as error:
        raw = error.read().decode(errors="replace")
        try:
            reason = json.loads(raw)["error"]["message"]
        except (ValueError, KeyError, TypeError):
            reason = raw[:200]
        raise DriveRefused(error.code, reason) from error


def create_folder(session: Session, name: str) -> str:
    metadata = json.dumps({"name": name, "mimeType": FOLDER_MIME}).encode()
    reply = drive_call(session, "POST", f"{DRIVE}/files?fields=id", body=metadata,
                       content_type="application/json")
    return json.loads(reply)["id"]


def create_log(session: Session, folder_id: str, name: str, text: str) -> str:
    """Upload a small file into the folder in one multipart request; returns its id."""
    boundary = secrets.token_hex(16)
    metadata = json.dumps({"name": name, "parents": [folder_id]})
    body = (
        f"--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{metadata}\r\n"
        f"--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n{text}\r\n"
        f"--{boundary}--\r\n"
    ).encode()
    reply = drive_call(session, "POST", f"{UPLOAD}/files?uploadType=multipart&fields=id", body=body,
                       content_type=f"multipart/related; boundary={boundary}")
    return json.loads(reply)["id"]


def list_names(session: Session, folder_id: str) -> list[str]:
    query = urllib.parse.urlencode({
        "q": f"'{folder_id}' in parents and trashed = false",
        "fields": "files(id,name)",
        "pageSize": "100",
    })
    reply = drive_call(session, "GET", f"{DRIVE}/files?{query}")
    return sorted(f["name"] for f in json.loads(reply)["files"])


def read_text(session: Session, file_id: str) -> str:
    return drive_call(session, "GET", f"{DRIVE}/files/{file_id}?alt=media").decode()


def share_with(session: Session, file_id: str, email: str) -> None:
    permission = json.dumps({"type": "user", "role": "writer", "emailAddress": email}).encode()
    drive_call(session, "POST", f"{DRIVE}/files/{file_id}/permissions?sendNotificationEmail=true",
               body=permission, content_type="application/json")


# --- The scenario ------------------------------------------------------------------------


def check_read(question: str, session: Session, file_id: str, expected: str) -> Check:
    try:
        text = read_text(session, file_id)
    except DriveRefused as refused:
        return Check(question, False, str(refused))
    return Check(question, text == expected, f"read {text!r}")


def check_lists(question: str, session: Session, folder_id: str, wanted: set[str]) -> Check:
    try:
        names = list_names(session, folder_id)
    except DriveRefused as refused:
        return Check(question, False, str(refused))
    return Check(question, wanted <= set(names), f"saw {names}")


def check_create(question: str, session: Session, folder_id: str, name: str, text: str) -> tuple[Check, str | None]:
    try:
        file_id = create_log(session, folder_id, name, text)
    except DriveRefused as refused:
        return Check(question, False, str(refused)), None
    return Check(question, True, f"made {name}"), file_id


def pause(message: str) -> None:
    input(f"\n>>> {message}\n    Press Return when ready. ")


def run() -> list[Check]:
    checks: list[Check] = []
    stamp = time.strftime("%Y%m%d-%H%M%S")
    folder_name = f"Moneytrack sync spike {stamp}"
    a_first, a_second, b_first = "device-a-1.log", "device-a-2.log", "device-b-1.log"

    pause("Step 1 of 4: sign in as person A (your browser opens).")
    alice, _ = sign_in("person A", picker=False, open_browser=True)
    folder_id = create_folder(alice, folder_name)
    a_first_id = create_log(alice, folder_id, a_first, "A wrote this first")
    print(f"  A made the folder {folder_name!r} with {a_first} in it.")
    email = input("\n>>> Person B's Google account email (used only to share the folder): ").strip()
    if not email:
        raise SpikeError("person B's email is needed to share the folder")
    share_with(alice, folder_id, email)
    print("  Shared the folder with B as an editor.")

    pause("Step 2 of 4: sign in as person B, WITHOUT the picker. Open the URL in a private "
          "window or another browser profile signed in as B.")
    bob, _ = sign_in("person B", picker=False, open_browser=False)
    checks.append(check_read("Without picking: B reads A's log by id", bob, a_first_id, "A wrote this first"))
    checks.append(check_lists("Without picking: B lists the folder", bob, folder_id, {a_first}))

    pause(f"Step 3 of 4: sign in as person B again, this time through the picker. In it, open "
          f"'Shared with me' and pick the FOLDER {folder_name!r} (not the file inside).")
    bob, picked = sign_in("person B", picker=True, open_browser=False)
    checks.append(Check("Picker returned the folder's id", folder_id in picked, f"picked {picked}"))
    checks.append(check_lists("After picking the folder: B lists it", bob, folder_id, {a_first}))
    checks.append(check_read("After picking the folder: B reads A's log inside", bob, a_first_id, "A wrote this first"))
    created, b_first_id = check_create("B writes its own log into A's folder", bob, folder_id, b_first, "B wrote this")
    checks.append(created)

    a_second_id = create_log(alice, folder_id, a_second, "A wrote this after B picked")
    print(f"\n  A added {a_second} after B's pick (a new device joining later looks like this).")
    checks.append(check_read("A file added after the pick: B reads it", bob, a_second_id, "A wrote this after B picked"))
    checks.append(check_lists("A file added after the pick: B's listing shows it", bob, folder_id, {a_second}))
    if b_first_id:
        checks.append(check_read("A reads B's log (made by the same app, by someone else)", alice, b_first_id, "B wrote this"))
        checks.append(check_lists("A's listing shows B's log", alice, folder_id, {b_first}))

    answer = input("\n>>> Step 4 of 4 (optional): also try B picking A's log FILE itself? [y/N] ").strip().lower()
    if answer == "y":
        print(f"  In the picker, open the folder and pick the file {a_first!r}.")
        bob, picked = sign_in("person B", picker=True, open_browser=False)
        checks.append(check_read("After picking the file itself: B reads it", bob, a_first_id, "A wrote this first"))

    print(f"\n  The folder {folder_name!r} is left in A's Drive; delete it when done.")
    return checks


def report(checks: list[Check]) -> None:
    print("\nResults\n")
    for check in checks:
        mark = "yes" if check.passed else "NO "
        print(f"  {mark}  {check.question}\n        {check.detail}")


PICK_RETRY_SECONDS = 30
PICK_RETRY_INTERVAL_SECONDS = 5


def recheck_pick() -> list[Check]:
    """Sign in through the picker once and try reading whatever was picked, retrying a while.

    Separates "the pick granted nothing" from "the grant took a moment to arrive".
    """
    session, picked = sign_in("the person picking", picker=True, open_browser=False)
    print(f"  The picker returned {picked or 'nothing'}.")
    checks: list[Check] = []
    for file_id in picked:
        deadline = time.monotonic() + PICK_RETRY_SECONDS
        while True:
            try:
                reply = drive_call(session, "GET", f"{DRIVE}/files/{file_id}?fields=name,mimeType")
                meta = json.loads(reply)
                checks.append(Check(f"Picked {file_id}: B can see it", True, f"{meta['name']} ({meta['mimeType']})"))
                break
            except DriveRefused as refused:
                if time.monotonic() > deadline:
                    checks.append(Check(f"Picked {file_id}: B can see it", False, f"after {PICK_RETRY_SECONDS}s: {refused}"))
                    break
                time.sleep(PICK_RETRY_INTERVAL_SECONDS)
    return checks


def overwrite(session: Session, file_id: str, text: str) -> None:
    drive_call(session, "PATCH", f"{UPLOAD}/files/{file_id}?uploadType=media", body=text.encode(),
               content_type="application/octet-stream")


def check_overwrite(question: str, session: Session, file_id: str, text: str) -> Check:
    try:
        overwrite(session, file_id, text)
    except DriveRefused as refused:
        return Check(question, False, str(refused))
    return Check(question, True, f"wrote {text!r}")


def slot_checks(file_id: str) -> list[Check]:
    """The two questions the slot design rests on, against a file A made and B picked once.

    1. Does B's pick outlive the sign-in it was made in? A fresh sign-in without the picker
       stands in for B's second device.
    2. Can B rewrite a file A made, and does each see the other's write?
    """
    stamp = time.strftime("%H:%M:%S")
    from_b = f"B rewrote this at {stamp}"
    from_a = f"A rewrote this after B, at {stamp}"

    pause("Check 1: sign in as person B, WITHOUT the picker (a new sign-in, like a second device).")
    bob, _ = sign_in("person B", picker=False, open_browser=False)
    checks = [check_readable("B, signed in afresh, still reads the file it picked earlier", bob, file_id)]
    checks.append(check_overwrite("B rewrites the file A made", bob, file_id, from_b))

    pause("Check 2: sign in as person A.")
    alice, _ = sign_in("person A", picker=False, open_browser=False)
    checks.append(check_read("A reads B's rewrite", alice, file_id, from_b))
    checks.append(check_overwrite("A writes again", alice, file_id, from_a))
    checks.append(check_read("B reads A's new write", bob, file_id, from_a))
    return checks


def check_readable(question: str, session: Session, file_id: str) -> Check:
    try:
        text = read_text(session, file_id)
    except DriveRefused as refused:
        return Check(question, False, str(refused))
    return Check(question, True, f"read {text!r}")


SLOT_COUNT = 3


def readable_after_pick(session: Session, file_id: str) -> Check:
    """Read a just-picked file, retrying while the grant arrives (it can lag the redirect)."""
    deadline = time.monotonic() + PICK_RETRY_SECONDS
    while True:
        try:
            return Check(f"Picked slot {file_id} is readable", True, f"read {read_text(session, file_id)!r}")
        except DriveRefused as refused:
            if time.monotonic() > deadline:
                return Check(f"Picked slot {file_id} is readable", False, f"after {PICK_RETRY_SECONDS}s: {refused}")
            time.sleep(PICK_RETRY_INTERVAL_SECONDS)


def multi_pick(email: str) -> list[Check]:
    """Can the person joining pick every slot in one picker session?"""
    folder_name = f"Moneytrack slots spike {time.strftime('%Y%m%d-%H%M%S')}"
    pause("Sign in as person A, who makes a folder of empty slots and shares it.")
    alice, _ = sign_in("person A", picker=False, open_browser=False)
    folder_id = create_folder(alice, folder_name)
    slots = {create_log(alice, folder_id, f"slot-{n}.log", f"slot {n}"): f"slot-{n}.log"
             for n in range(1, SLOT_COUNT + 1)}
    share_with(alice, folder_id, email)
    print(f"  Made {folder_name!r} with {sorted(slots.values())} and shared it with B.")

    pause(f"Sign in as person B through the picker. It should show only the {SLOT_COUNT} slot files; "
          f"select ALL of them at once (Cmd-click or Shift-click), then Select.")
    bob, picked = sign_in("person B", picker=True, open_browser=False, only_files=list(slots))
    got = [slots.get(i, i) for i in picked]
    checks = [Check(f"One picker session returned all {SLOT_COUNT} slots", set(slots) <= set(picked), f"picked {got}")]
    checks += [readable_after_pick(bob, file_id) for file_id in picked if file_id in slots]
    return checks


def main() -> int:
    try:
        client_credentials()
        args = sys.argv[1:]
        if args == ["recheck-pick"]:
            checks = recheck_pick()
        elif len(args) == 2 and args[0] == "slot-checks":
            checks = slot_checks(args[1])
        elif len(args) == 2 and args[0] == "multi-pick":
            checks = multi_pick(args[1])
        else:
            checks = run()
    except SpikeError as error:
        print(f"\nStopped: {error}", file=sys.stderr)
        return 1
    except DriveRefused as refused:
        print(f"\nStopped: a setup step was refused by Drive: {refused}", file=sys.stderr)
        return 1
    except urllib.error.URLError as error:
        print(f"\nStopped: could not reach Google: {error.reason}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        print("\nStopped.", file=sys.stderr)
        return 130
    report(checks)
    return 0


if __name__ == "__main__":
    sys.exit(main())
