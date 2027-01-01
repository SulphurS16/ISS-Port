r"""The download for players, put together and looked through: local/package/ISS-Port-<version>/ and the same as a zip, with its SHA-256.

  python tools/release/package.py [--no-build] [--profile dist|release]

Only what is listed here goes in: launcher, game (SDL is part of both), FFmpeg's decoder, AMD's and Intel's upscalers with their licences, README.txt, licences, and the list of all that
(files.txt, by which the launcher updates and removes the port). Nothing of the game, no keys, nothing of this PC; NVIDIA's DLSS isn't in it (the launcher fetches it from NVIDIA). It is refused when a program
holds a path of this PC or its user's name, needs a library that isn't Windows' own or in the download, or when anything else lies in the folder. With the owner's signing key there
(`tools/release/key.sh`) the zip is signed for the launcher's updates. Nothing is published: a release is prepared in C:\\Port Releases and only when the owner asks for it.

Built with Cargo's `dist` profile (`release`, without LTO and PGO). Beside it `<name>-debug` keeps what turns the addresses of a player's report into places
of the code. (From the owner's First Light port, `tools/package.py`, which has it from SOTC's.)"""
import hashlib, os, re, shutil, struct, subprocess, sys, textwrap, zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT = os.path.join(ROOT, 'local', 'package')
HOST = 'x86_64-pc-windows-msvc'
TARGET = os.path.join(ROOT, 'local', 'target-package')
UPSCALERS = {
    'amd_fidelityfx_loader_vk.dll': '38a56a01fb3565c0757d9f5c1e4e69de4b65e5f2e5769b323b200dc1f142bab9',
    'amd_fidelityfx_upscaler_vk.dll': '4a7e895af6e0b615d40a84d59eb8c2b1054ad91cdd0c739567940270d51bdab7',
    'libxess.dll': '251659dd84a3e84de67c886a4186e01f3eca49b00641906fe38bb6b807e5d5b7',
    'LICENSE-FidelityFX.md': None, 'LICENSE-XeSS.txt': None, 'THIRD-PARTY-XeSS.txt': None}
PROGRAMS = ('iss.exe', 'iss-launcher.exe')
# Windows' own libraries (and what the makers' upscalers alone may need: the Visual C++ runtime, and Vulkan's loader from the graphics driver, without which there is no picture to begin with).
SYSTEM = re.compile(r'^(api-ms-win-.*|ext-ms-.*|kernel32|kernelbase|ntdll|user32|gdi32|advapi32|ole32|oleaut32|shell32|shlwapi|setupapi|cfgmgr32|hid|imm32|winmm|psapi|pdh|dbghelp|bcrypt|bcryptprimitives|'
                    r'ws2_32|version|wevtapi|winhttp|dwmapi|uxtheme|propsys|mf.*|avrt|dxgi|d3d12|powrprof|userenv|crypt32|combase|rpcrt4|secur32|synchronization)\.dll$', re.I)
RUNTIME = re.compile(r'^(msvcp140.*|vcruntime140.*)\.dll$', re.I)

TESTED = """On one PC only, with Windows 11, an AMD Ryzen 9 5900X, 32 GB of memory and an
NVIDIA GeForce RTX 4090, by scripts that play the game and look at its pictures.
Nobody has tried it yet on AMD's or Intel's graphics cards, on small ones, on
HDR displays, with real controllers, or from the game's start to its end."""


def stop(why):
    sys.exit('not packaged: ' + why)


def build(profile):
    home = os.path.expanduser('~')
    cargo = os.environ.setdefault('CARGO_HOME', os.path.join(ROOT, 'local', 'cargo'))
    sysroot = subprocess.run(['rustc', '--print', 'sysroot'], capture_output=True, text=True, check=True).stdout.strip()
    # (Where this PC keeps the sources must not be in the programs: neither our own paths nor the crates' nor Rust's. Frame pointers as in `.cargo/config.toml`.)
    flags = [f'--remap-path-prefix={a}={b}' for a, b in ((ROOT, 'iss'), (os.path.abspath(cargo), 'cargo'), (sysroot, 'rust'), (home, 'home'))]
    flags += ['-C', 'force-frame-pointers=yes', '-C', 'target-feature=+crt-static', '-C', 'link-arg=/PDBALTPATH:%_PDB%']
    # (SDL's checks of itself name their source file by its whole path: the function's name instead. By the compiler's own variable, where # stands for =; SDL's build doesn't hand flags on.)
    # (A CMake that knows Visual Studio, where tools/env.sh names one.)
    m = re.search(r'^shared=/(\w)(/\S+)$', open(os.path.join(ROOT, 'tools', 'env.sh'), encoding='utf-8').read(), re.M)
    if 'CMAKE' not in os.environ and m and os.path.isfile(f'{m[1]}:{m[2]}'):
        os.environ['CMAKE'] = f'{m[1]}:{m[2]}'
    env = dict(os.environ, CARGO_ENCODED_RUSTFLAGS='\x1f'.join(flags), CL=(os.environ.get('CL', '') + ' /DSDL_FILE#__FUNCTION__').strip())
    subprocess.run(['cargo', 'build', '--locked', '--offline', '--profile', profile, '--target', HOST, '--target-dir', TARGET, '-p', 'iss', '-p', 'iss-launcher'], cwd=ROOT, env=env, check=True)


def imports(path):
    """The libraries a program names (its import table and the one for later)."""
    b = open(path, 'rb').read()
    pe = struct.unpack_from('<I', b, 60)[0]
    n, opt = struct.unpack_from('<H', b, pe + 6)[0], pe + 24
    dirs = opt + 112
    sec = opt + struct.unpack_from('<H', b, pe + 20)[0]
    parts = [struct.unpack_from('<IIII', b, sec + 40 * k + 8) for k in range(n)]
    at = lambda rva: next((rva - v + raw for size, v, rs, raw in parts if v <= rva < v + max(size, rs)), None)
    text = lambda o: b[o:b.index(b'\0', o)].decode('latin1')
    out = []
    for d, step, name in ((1, 20, 12), (13, 32, 4)):
        rva = struct.unpack_from('<I', b, dirs + 8 * d)[0]
        o = at(rva) if rva else None
        while o:
            r = struct.unpack_from('<I', b, o + name)[0]
            if not r: break
            out.append(text(at(r))); o += step
    return out


def own_license():
    """The page on the port's own license (the GPL's notice and the permission for DLSS and XeSS) as plain text."""
    there = [p for p in (os.path.join(ROOT, 'release', 'docs', 'license.md'), os.path.join(ROOT, 'docs', 'license.md')) if os.path.isfile(p)]
    if not there: stop('docs/license.md is missing')
    t = open(there[0], encoding='utf-8').read().replace('[LICENSE](', '[LICENSE.txt](')
    t = re.sub(r'\[([^\]]+)\]\([^)]*\)', r'\1', t).replace('Back to the main page\n\n', '').replace('`', '')
    if 'Additional permission under GNU GPL version 3 section 7' not in t: stop('the permission for DLSS and XeSS is missing')
    out = []
    for l in t.strip().split('\n\n'):
        out.append(l.lstrip('# ') + '\n' + '-' * len(l.lstrip('# ')) if l.startswith('#') else textwrap.fill(l, 78))
    return '\n\n'.join(out) + '\n'


def main(a):
    profile, make = 'dist', True
    while a:
        k = a.pop(0)
        if k == '--no-build': make = False
        elif k == '--profile': profile = a.pop(0)
        else: sys.exit(__doc__)
    version = re.search(r'^version = "(.+)"', open(os.path.join(ROOT, 'Cargo.toml'), encoding='utf-8').read(), re.M)[1]
    if make: build(profile)
    made = os.path.join(TARGET, HOST, profile)
    name = f'ISS-Port-{version}'
    d = os.path.join(OUT, name)
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(os.path.join(d, 'upscalers')); os.makedirs(os.path.join(d, 'licenses'))
    put = lambda src, to: shutil.copy2(src, os.path.join(d, to)) if os.path.isfile(src) else stop(f'{src} is missing')
    for f in PROGRAMS: put(os.path.join(made, f), f)
    put(os.path.join(ROOT, 'local', 'video', 'h264.dll'), 'h264.dll')
    for f, sha in UPSCALERS.items():
        src = os.path.join(ROOT, 'local', 'upscalers', f)
        if sha and hashlib.sha256(open(src, 'rb').read()).hexdigest() != sha: stop(f'{f} is not the recorded version (docs/PROVENANCE.md)')
        put(src, f'upscalers/{f}')
    # Licences: the port's own, and those of all it is built with.
    put(os.path.join(ROOT, 'LICENSE'), 'licenses/LICENSE.txt')
    if 'GNU GENERAL PUBLIC LICENSE' not in open(os.path.join(ROOT, 'LICENSE'), encoding='utf-8').read(200): stop('LICENSE is not the GPL')
    open(os.path.join(d, 'licenses', 'ISS-Port.txt'), 'w', encoding='utf-8', newline='\n').write(own_license())
    put(os.path.join(ROOT, 'THIRD_PARTY.md'), 'licenses/THIRD_PARTY.md')
    put(os.path.join(ROOT, 'assets', 'fonts', 'Inter-LICENSE.txt'), 'licenses/Inter.txt')
    for f, to in (('sdl.txt', 'SDL3.txt'), ('ffmpeg-LGPL-2.1.txt', 'FFmpeg-LGPL-2.1.txt')): put(os.path.join(ROOT, 'licenses', f), f'licenses/{to}')
    subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tools', 'release', 'notices.py'), os.path.join(d, 'licenses', 'NOTICES.txt')], cwd=ROOT, check=True)
    t = open(os.path.join(ROOT, 'release', 'PLAYER_README.txt'), encoding='utf-8').read().replace('@VERSION@', version).replace('@TESTED@', TESTED)
    open(os.path.join(d, 'README.txt'), 'w', encoding='utf-8', newline='\r\n').write(t)
    files = lambda: sorted(os.path.relpath(os.path.join(b, f), d).replace('\\', '/') for b, _, l in os.walk(d) for f in l)
    listed = sorted([*files(), 'files.txt'])
    open(os.path.join(d, 'files.txt'), 'w', encoding='utf-8', newline='\n').write(''.join(f'{f}\n' for f in listed))

    # Looked through.
    home, user = os.path.expanduser('~'), os.environ.get('USERNAME', '')
    needles = [ROOT, ROOT.replace('\\', '/'), home, home.replace('\\', '/'), 'C:\\Ports', 'C:/Ports'] + ([f'\\{user}\\', f'/{user}/'] if len(user) >= 4 else [])
    for f in PROGRAMS + ('h264.dll',):
        b = open(os.path.join(d, f), 'rb').read()
        low, wide = b.lower(), b.decode('utf-16-le', 'ignore').lower() + b[1:].decode('utf-16-le', 'ignore').lower()
        for n in needles:
            if n.lower().encode() in low or n.lower() in wide: stop(f'{f} holds a path of this PC')
    there = {f.lower() for _, _, l in os.walk(d) for f in l}
    for base, _, l in os.walk(d):
        for f in l:
            if f.lower().endswith(('.exe', '.dll')):
                for i in imports(os.path.join(base, f)):
                    if not (SYSTEM.match(i) or i.lower() in there or ('upscalers' in base and (RUNTIME.match(i) or i.lower() == 'vulkan-1.dll'))): stop(f'{f} needs {i}, which Windows does not bring')
    if any('nvngx' in f or f.endswith(('.pkg', '.psarc', '.prx', '.sprx', '.trp', '.key')) for f in there): stop('something is in it that must not be')
    z = os.path.join(OUT, name + '.zip')
    with zipfile.ZipFile(z, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as out:
        for f in files(): out.write(os.path.join(d, f), f)
    sha = hashlib.sha256(open(z, 'rb').read()).hexdigest()
    open(z + '.sha256', 'w', newline='\n').write(f'{sha}  {name}.zip\n')
    # (For `release.py`: of which commit it is, where nothing was changed since. Notes, reports and the tests' lists don't go into it: those may change while it is built.)
    git = lambda *c: subprocess.run(['git', '-C', ROOT, *c], capture_output=True, text=True)
    of, open_ = git('rev-parse', 'HEAD'), git('status', '--porcelain', '--untracked-files=no', '--', '.', ':!docs', ':!release/reports', ':!tools/run').stdout.strip()
    if of.returncode == 0 and not open_: open(z + '.commit', 'w', newline='\n').write(of.stdout.strip() + '\n')
    elif os.path.exists(z + '.commit'): os.remove(z + '.commit')
    # (Signed with the owner's key, which lies outside Git: the launcher takes no other update.)
    key = os.path.join(ROOT, 'local', 'keys', 'update-signing-key.pem')
    if os.path.isfile(key):
        subprocess.run(['openssl', 'pkeyutl', '-sign', '-inkey', key, '-rawin', '-in', z, '-out', z + '.sig'], check=True)
    for f in files(): print(f'{os.path.getsize(os.path.join(d, f)):>12,}  {f}')
    print(f'{z}: {os.path.getsize(z) / 1e6:.1f} MB, SHA-256 {sha}{"" if os.path.isfile(key) else ", not signed (no key yet: tools/release/key.sh)"}')
    # (What tells the addresses in a player's report apart: stays here.)
    keep = os.path.join(OUT, name + '-debug')
    os.makedirs(keep, exist_ok=True)
    for f in ('iss.pdb', 'iss_launcher.pdb'):
        if os.path.isfile(os.path.join(made, f)): shutil.copy2(os.path.join(made, f), os.path.join(keep, f))


if __name__ == '__main__':
    main(sys.argv[1:])
