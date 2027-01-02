name := 'cosmic-ext-applet-avestruz'
appid := 'io.github.glima.CosmicExtAppletAvestruz'
# The applet's name and id in versions up to 0.1.9, whose place this one
# takes (the `cosmic-` names are for COSMIC's own software). An install of one
# of those has files by these names, which installing and uninstalling remove.
replaced-name := 'cosmic-applet-avestruz'
replaced-appid := 'io.github.cosmic-applet-avestruz'
rootdir := ''
prefix := '/usr'

# `install` normally runs under sudo, but which program opens `nostr:` links
# is each user's own setting: that one command is run back as whoever invoked
# sudo, or it lands in root's home and changes nothing for them.
as-invoking-user := if env('SUDO_USER', '') != '' { 'sudo -u ' + env('SUDO_USER', '') } else { '' }

# Installation paths

base-dir := absolute_path(clean(rootdir / prefix))
cargo-target-dir := env('CARGO_TARGET_DIR', 'target')
bloat-target := cargo-target-dir / 'release-bloat' / name
bin-dst := base-dir / 'bin' / name
desktop-dst := base-dir / 'share' / 'applications' / appid + '.desktop'
open-desktop-dst := base-dir / 'share' / 'applications' / appid + '.open.desktop'
metainfo-dst := base-dir / 'share' / 'metainfo' / appid + '.metainfo.xml'
icon-dst := base-dir / 'share' / 'icons' / 'hicolor' / 'scalable' / 'apps' / appid + '.svg'
icon-symbolic-dst := base-dir / 'share' / 'icons' / 'hicolor' / 'symbolic' / 'apps' / appid + '-symbolic.svg'
icon-scalable-symbolic-dst := base-dir / 'share' / 'icons' / 'hicolor' / 'scalable' / 'apps' / appid + '-symbolic.svg'

default: build-release

clean:
    rm -rf {{ coverage-dir }}
    cargo clean

# Compiles with debug profile
build-debug *args:
    cargo build {{ args }}

# Compiles with release profile
build-release *args: (build-debug '--release' args)

# Prepares the vendored source RPM for COPR (does not compile or upload)
build-srpm ref='HEAD' release='1':
    bash packaging/rpm/build-srpm.sh {{ quote(ref) }} {{ quote(release) }}

# Runs a formatting check, clippy check, complexity check, unused dependency check, commit-message check, licence check, and security audit
check *args:
    #!/usr/bin/env bash
    set -euo pipefail
    echo "Checking formatting..."
    cargo fmt --all -- --check
    cargo clippy --all-features {{ args }} -- -W dead_code -D warnings
    # Clippy above deliberately omits --all-targets: the production lint set
    # (unwrap_used, indexing_slicing, …) is wrong for test code. That leaves
    # test code uncompiled, so build it here.
    echo "Checking that tests compile..."
    cargo test --no-run --all-features
    echo "Checking how tangled the functions are..."
    just complexity
    echo "Checking for unused dependencies..."
    if command -v cargo >/dev/null 2>&1 && cargo --list | grep -q machete; then
        cargo machete || exit 1
    else
        echo "cargo-machete not found, skipping unused dependency check (install with: cargo install cargo-machete)"
    fi
    echo "Checking commit messages..."
    if command -v cog >/dev/null 2>&1; then
        # Conventional Commits, from the last tag forward. Types beyond the
        # defaults are declared in cog.toml, and each one has a section in
        # cliff.toml, so a subject that passes here cannot fall out of the
        # release notes. Until there is a tag, cog has nowhere to start
        # from and says so as an error: the whole history is checked.
        if [ -n "$(git tag --list 'v[0-9]*')" ]; then
            cog check --from-latest-tag || exit 1
        else
            cog check || exit 1
        fi
    else
        echo "cocogitto not found, skipping commit-message check (install with: cargo install cocogitto)"
    fi
    echo "Checking that the documentation builds..."
    just doc
    echo "Checking the diagrams in the documentation..."
    just mermaid-check
    echo "Checking dependency licences..."
    if command -v cargo-deny >/dev/null 2>&1; then
        # Allow list and exceptions live in deny.toml. The project is MIT, so
        # this gates what a new dependency may drag in — the licence of a
        # transitive crate is as binding as a direct one.
        cargo deny check licenses --hide-inclusion-graph || exit 1
    else
        echo "cargo-deny not found, skipping licence check (install with: cargo install cargo-deny)"
    fi
    echo "Running cargo audit for security vulnerabilities..."
    if command -v cargo-audit >/dev/null 2>&1; then
        # A vulnerability fails the check. What is ignored below is warned
        # of, not vulnerable (unmaintained, or unsound in a way not reached
        # here), comes in under a dependency that asks for that version,
        # and can't be moved from this side.
        cargo audit \
            --ignore RUSTSEC-2024-0436 `# paste (unmaintained) — via metal (macOS-only) → wgpu-hal → wgpu → cryoglyph → iced_wgpu → libcosmic` \
            --ignore RUSTSEC-2026-0186 `# memmap2 0.8 (unsound) — via xkbcommon 0.7 → iced_winit → libcosmic. Everything else here is on the unaffected 0.9; clears when iced_winit moves to xkbcommon 0.8 or later, which ask for memmap2 ^0.9` \
            --ignore RUSTSEC-2026-0192 `# ttf-parser (unmaintained) — via fontdb, owned_ttf_parser and rustybuzz, all under libcosmic` \
            --ignore RUSTSEC-2026-0206 `# rustybuzz (unmaintained) — via usvg → resvg → iced_tiny_skia → iced → libcosmic` \
            --ignore RUSTSEC-2026-0253 `# lru 0.16 (unsound) — via cryoglyph → iced_wgpu → libcosmic, which asks for lru ^0.16; the fix is in 0.18.2, which everything else here is on` \
            --ignore RUSTSEC-2026-0370 `# zvariant 5 (unmaintained) — under zbus 5, which accesskit_unix, atspi and ashpd ask for, all under libcosmic` \
            --ignore RUSTSEC-2026-0371 `# zbus_names 4 (unmaintained) — the same zbus 5` \
            --ignore RUSTSEC-2026-0372 `# zvariant_derive 5 (unmaintained) — the same zbus 5` \
            --ignore RUSTSEC-2026-0374 `# basic-toml (unmaintained) — via i18n-config, under the proc macros i18n-embed-fl and i18n-embed-impl: it reads i18n.toml when the program is built, and is no part of it` \
            --ignore RUSTSEC-2026-0543 `# chrono (unmaintained) — ours: tracing-subscriber's "chrono" feature, which puts the local time on a log line. Its other way to local time (the "time" crate) can't tell the local offset once there are threads` \
            --ignore RUSTSEC-2026-0574 `# heapless 0.8 (unsound; this and the eight below) — a dependency of faster-hex 0.10, under nostr, which uses it only without its "alloc" feature; nostr turns "alloc" on, so none of it is called. Clears when nostr moves to faster-hex 2, which asks for the fixed heapless ^0.9.4` \
            --ignore RUSTSEC-2026-0575 \
            --ignore RUSTSEC-2026-0576 \
            --ignore RUSTSEC-2026-0577 \
            --ignore RUSTSEC-2026-0578 \
            --ignore RUSTSEC-2026-0579 \
            --ignore RUSTSEC-2026-0580 \
            --ignore RUSTSEC-2026-0581 \
            --ignore RUSTSEC-2026-0582
    else
        echo "cargo-audit not found, skipping security audit (install with: cargo install cargo-audit)"
    fi

# Reformat the whole workspace (fixes what `just check`'s rustfmt gate reports)
fmt:
    cargo fmt --all

# Run tests
test *args:
    #!/usr/bin/env bash
    set -euo pipefail
    if command -v cargo-nextest >/dev/null 2>&1; then
        cargo nextest run --no-fail-fast --status-level=skip {{ args }}
    else
        echo "cargo-nextest not found, falling back to cargo test"
        cargo test {{ args }}
    fi

# Code statistics via tokei
stats:
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v tokei >/dev/null 2>&1; then
        echo "Error: tokei not found. Install with: cargo install tokei"
        exit 1
    fi
    tokei .

# Fuzz-test parsing targets (requires nightly: rustup toolchain install nightly)
# Usage: just fuzz                 — run all targets for 60s each
#        just fuzz note_content    — run a single target

# just fuzz note_content 0 — run until interrupted (Ctrl-C)
fuzz target="" duration="60":
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v cargo-fuzz >/dev/null 2>&1; then
        echo "Error: cargo-fuzz not found. Install with: cargo install cargo-fuzz"
        exit 1
    fi
    # For this machine, said outright: cargo-fuzz builds for whatever it
    # was itself built for, and one fetched ready-made is a musl build,
    # which the sanitizer can't be linked into.
    host=$(rustc +nightly -vV | sed -n 's/^host: //p')
    if [ -n "{{ target }}" ]; then
        echo "═══ Fuzzing: {{ target }} ═══"
        if [ "{{ duration }}" = "0" ]; then
            cargo +nightly fuzz run --target "$host" "fuzz_{{ target }}"
        else
            cargo +nightly fuzz run --target "$host" "fuzz_{{ target }}" -- -max_total_time="{{ duration }}"
        fi
    else
        for t in $(cargo +nightly fuzz list 2>/dev/null); do
            echo ""
            echo "═══ Fuzzing: ${t} ({{ duration }}s) ═══"
            cargo +nightly fuzz run --target "$host" "$t" -- -max_total_time="{{ duration }}"
        done
        echo ""
        echo "All fuzz targets passed ✓"
    fi

# Coverage directory

coverage-dir := 'coverage'

# Run coverage analysis (HTML + LCOV) with cargo-llvm-cov
coverage:
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v cargo-llvm-cov >/dev/null 2>&1; then
        echo "Error: cargo-llvm-cov not found. Install with: cargo install cargo-llvm-cov"
        exit 1
    fi
    THREADS=$(( $(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4) / 2 ))
    [ "$THREADS" -lt 1 ] && THREADS=1
    rm -rf {{ coverage-dir }}
    mkdir -p {{ coverage-dir }}
    echo "Generating HTML coverage report"
    cargo llvm-cov \
        --html \
        --ignore-filename-regex '/tests?/|/target/' \
        -- --test-threads="$THREADS"
    if [ -d target/llvm-cov/html ]; then
        cp -r target/llvm-cov/html {{ coverage-dir }}/html
    fi
    echo "Generating LCOV report"
    cargo llvm-cov \
        --no-clean \
        --lcov --output-path {{ coverage-dir }}/lcov.info \
        --ignore-filename-regex '/tests?/|/target/' \
        --summary-only \
        -- --test-threads="$THREADS"
    echo ""
    echo "Coverage reports:"
    echo "  HTML: {{ coverage-dir }}/html/index.html"
    echo "  LCOV: {{ coverage-dir }}/lcov.info"
    if command -v xdg-open >/dev/null 2>&1; then
        xdg-open {{ coverage-dir }}/html/index.html >/dev/null 2>&1 || true
    fi

# Print a text-only coverage summary (no HTML output)
coverage-summary:
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v cargo-llvm-cov >/dev/null 2>&1; then
        echo "Error: cargo-llvm-cov not found. Install with: cargo install cargo-llvm-cov"
        exit 1
    fi
    THREADS=$(( $(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4) / 2 ))
    [ "$THREADS" -lt 1 ] && THREADS=1
    cargo llvm-cov --no-report \
        -- --test-threads="$THREADS"
    cargo llvm-cov report --summary-only

# Analyze binary size by crate and function using cargo-bloat
bloat-check:
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v cargo-bloat >/dev/null 2>&1; then
        echo "Error: cargo-bloat not found. Install with: cargo install cargo-bloat"
        exit 1
    fi
    echo ""
    echo "Building with release-bloat profile (preserves symbols)"
    cargo build --profile release-bloat
    echo ""
    echo "Binary Size Overview"
    echo "Analysis binary size (with symbols):"
    ls -lh {{ bloat-target }} | awk '{print "  " $5}'
    echo "Stripped size (production equivalent):"
    TEMP_STRIPPED=$(mktemp)
    cp {{ bloat-target }} "$TEMP_STRIPPED"
    strip "$TEMP_STRIPPED"
    ls -lh "$TEMP_STRIPPED" | awk '{print "  " $5}'
    rm "$TEMP_STRIPPED"
    echo ""
    echo "Section breakdown:"
    size {{ bloat-target }}
    echo ""
    echo "Top 30 Crates by Size"
    cargo bloat --profile release-bloat --crates -n 30
    echo ""
    echo "Top 20 Functions by Size"
    cargo bloat --profile release-bloat -n 20
    echo ""
    echo "Tip: Run 'just build-release' to create production binary with symbols stripped"

# What rustdoc is told, building the documentation: to put the script that
# draws the diagrams in every page's head (see docs/rustdoc-header.html, named
# from here, where cargo runs rustdoc), and to take a link that leads nowhere
# for an error.
rustdocflags := '--html-in-header docs/rustdoc-header.html -D warnings'

# Build documentation (including private items), with its diagrams drawn
doc *args:
    RUSTDOCFLAGS='{{ rustdocflags }}' cargo doc --document-private-items --no-deps {{ args }}

# Build documentation and open in browser
doc-open: (doc '--open')

# Assemble the project website (site/ plus the icon) into target/site,
# exactly as the Pages workflow publishes it: the scene and three.js packed
# into one file, the documentation `just doc` builds under doc/, and the
# download table filled from the latest GitHub release when `gh` can reach
# one. Needs npm. `just site-open` shows it.
site out=(cargo-target-dir / 'site'): doc
    #!/usr/bin/env bash
    set -euo pipefail
    npm ci --prefix site --omit=dev --ignore-scripts --no-audit --no-fund --silent
    rm -rf "{{ out }}"
    mkdir -p "{{ out }}/assets" "{{ out }}/scene"
    cp site/index.html site/style.css "{{ out }}/"
    cp site/scene/boot.js "{{ out }}/scene/"
    site/node_modules/.bin/esbuild site/scene/world.js --bundle --format=esm --minify \
        --target=es2022 --legal-comments=eof --log-level=warning --outfile="{{ out }}/scene/world.js"
    cp -r site/assets/models site/assets/tex site/assets/still.jpg "{{ out }}/assets/"
    # The icon as it is, for the page, which stands it on a ground; and
    # on a ground of its own, for the tab the page is in, which may be
    # dark.
    cp resources/icon.svg resources/icon-badge.svg "{{ out }}/assets/"
    # The pictures what Avestruz says of itself has (see `just handler`),
    # as any client can show them. The icon, on a ground of its own and
    # with room around it, for where it is cut to a circle or shown on a
    # dark page; square, the round corners of its ground filled in:
    # rsvg-convert -w 512 -h 512 -b '#efe6d6' resources/icon-badge.svg -o site/assets/icon.png
    # And the top of the screenshot, three times as wide as it is tall,
    # for a banner:
    # magick resources/screenshot_applet.png -crop 1068x356+10+10 +repage -background '#25282e' -flatten -strip site/assets/banner.png
    cp site/assets/icon.png site/assets/banner.png "{{ out }}/assets/"
    # The documentation, as rustdoc wrote it. It has no page of its own at
    # the top, so doc/ goes to the crate's.
    cp -r "{{ cargo-target-dir / 'doc' }}" "{{ out }}/doc"
    printf '%s\n' '<!doctype html><meta charset="utf-8"><title>Avestruz documentation</title>' \
        '<meta http-equiv="refresh" content="0; url=cosmic_ext_applet_avestruz/index.html">' \
        '<link rel="canonical" href="cosmic_ext_applet_avestruz/index.html">' \
        '<a href="cosmic_ext_applet_avestruz/index.html">The documentation</a>' > "{{ out }}/doc/index.html"
    # The addresses the documentation has under the crate's name in versions
    # up to 0.1.9, each leading to the page it is now. A target directory
    # that was documented under that name still has those pages, which
    # rustdoc leaves: they are of no crate there is, and are not published.
    rm -rf "{{ out }}/doc/{{ replace(replaced-name, '-', '_') }}" "{{ out }}/doc/src/{{ replace(replaced-name, '-', '_') }}"
    python3 site/redirects.py "{{ out }}/doc" {{ replace(replaced-name, '-', '_') }} {{ replace(name, '-', '_') }}
    { gh release view --repo glima/avestruz --json tagName,url,assets 2>/dev/null || true; } \
        | python3 site/downloads.py "{{ out }}/index.html"
    echo "Site assembled in {{ out }}"

# Assemble the website, serve it on this machine and open it in the
# browser, with the scene on (`just site-open ''` opens it as a visitor
# gets it: the scene only where it would run well). Ctrl+C stops serving.
site-open query='?mode=hifi' port='8000': site
    #!/usr/bin/env python3
    import functools, http.server, subprocess, sys

    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory="{{ cargo-target-dir / 'site' }}")
    try:
        # Bound before the browser is sent there, so it finds it listening.
        server = http.server.ThreadingHTTPServer(("127.0.0.1", {{ port }}), handler)
    except OSError as error:
        sys.exit(f"could not serve on port {{ port }} ({error.strerror}): try `just site-open '{{ query }}' 8001`")
    url = "http://127.0.0.1:{{ port }}/{{ query }}"
    print(f"Serving {url} (Ctrl+C stops)")
    subprocess.run(["xdg-open", url], check=False)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass

# Make the website scene's props again (site/assets/models, site/assets/tex),
# all of them or those named: SolidCraft shapes them, TextureCraft surfaces
# them, glTF Transform packs them. See site/craft/README.md.
site-props *names:
    npm ci --prefix site --ignore-scripts --no-audit --no-fund --silent
    python3 site/craft/build.py {{ names }}

# Take the picture of the scene the website shows where the scene itself
# is not drawn (site/assets/still.jpg). Needs Playwright with Chromium.
site-still: site
    python3 site/craft/still.py "{{ cargo-target-dir / 'site' }}" site/assets/still.jpg

# Hold every function under src/ to a ceiling on its cyclomatic complexity (`--list N` also lists those at N or above)
complexity *args:
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v rust-code-analysis-cli >/dev/null 2>&1; then
        echo "rust-code-analysis-cli not found, skipping the complexity check (install with: cargo install --git https://github.com/mozilla/rust-code-analysis rust-code-analysis-cli)"
        exit 0
    fi
    # What it can't parse it still puts a number to, and the number is
    # wrong. Its release on crates.io (0.0.25, which a build from its
    # repository also calls itself) takes an async closure for a mistake.
    unread="$(rust-code-analysis-cli --find ERROR --paths src)"
    if [ -n "$unread" ]; then
        printf '%s\n' "$unread"
        echo "rust-code-analysis-cli could not parse what is above, so its numbers are not to be had: if it is the release from crates.io, build it from its repository instead" >&2
        exit 1
    fi
    metrics="$(mktemp -d)"
    trap 'rm -rf "$metrics"' EXIT
    rust-code-analysis-cli --metrics --paths src --output-format json --output "$metrics"
    # The ceiling, and the functions that are let be: tools/complexity.
    python3 -B tools/complexity/check.py {{ args }} "$metrics"

# Parse the diagrams in the doc comments, which rustdoc builds without reading
mermaid-check:
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v node >/dev/null 2>&1; then
        echo "node not found, skipping the diagram check (install Node.js 20 or newer)"
    elif [ ! -d tools/mermaid-check/node_modules ]; then
        echo "tools/mermaid-check has no node_modules, skipping the diagram check (install with: npm ci --prefix tools/mermaid-check)"
    else
        node tools/mermaid-check/check.mjs src
    fi

# Run the application for testing purposes. Outside the panel the applet is a
# small window holding its button; logs go to the terminal.
run *args:
    env RUST_BACKTRACE=full cargo run --release {{ args }}

# Internal: removes the files of an install of a version this one takes the
# place of (see `replaced-name`). With those files left, the panel is
# offered two applets, and a `nostr:` link two programs to open it.
[private]
_remove-replaced:
    rm -f {{ base-dir / 'bin' / replaced-name }} \
        {{ base-dir / 'share' / 'applications' / replaced-appid + '.desktop' }} \
        {{ base-dir / 'share' / 'applications' / replaced-appid + '.open.desktop' }} \
        {{ base-dir / 'share' / 'metainfo' / replaced-appid + '.metainfo.xml' }} \
        {{ base-dir / 'share' / 'icons' / 'hicolor' / 'scalable' / 'apps' / replaced-appid + '.svg' }} \
        {{ base-dir / 'share' / 'icons' / 'hicolor' / 'symbolic' / 'apps' / replaced-appid + '-symbolic.svg' }} \
        {{ base-dir / 'share' / 'icons' / 'hicolor' / 'scalable' / 'apps' / replaced-appid + '-symbolic.svg' }}

# Installs release build
install: (_install 'release')

# Installs debug build (unstripped, unoptimised — useful for debugging)
install-debug: (_install 'debug')

# Internal: install binary from the given profile plus shared resources.
# The one icon goes in under its symbolic name too, the name the desktop
# entry asks for: what lists the applets then draws it in the theme's
# foreground, light on a dark theme and dark on a light one.
# A second desktop entry says what opens a `nostr:` link: the program,
# told to say the link to the applet that is running. The applet's own
# entry is run by the panel, with nothing after it.
# Installed onto this machine (no `rootdir`, which is a package being put
# together), the desktop is told of the entry and Avestruz is made what
# opens such links for whoever installs, who also has their yt-dlp seen
# to: see below. Both are best-effort. Last, the applet the panel runs is
# told to end, and the panel starts the one just installed in its place
# (see `tools/restart-applet.sh`): the panel itself, and whatever else is
# on it, goes on as it was.
[private]
_install profile: _remove-replaced
    install -Dm0755 {{ cargo-target-dir / profile / name }} {{ bin-dst }}
    install -Dm0644 resources/app.desktop {{ desktop-dst }}
    install -Dm0644 resources/app-open.desktop {{ open-desktop-dst }}
    -{{ if rootdir == '' { 'update-desktop-database ' + base-dir / 'share' / 'applications' + ' 2>/dev/null' } else { 'true' } }}
    -{{ if rootdir == '' { as-invoking-user + ' xdg-mime default ' + appid + '.open.desktop x-scheme-handler/nostr' } else { 'true' } }}
    install -Dm0644 resources/app.metainfo.xml {{ metainfo-dst }}
    install -Dm0644 resources/icon.svg {{ icon-dst }}
    install -Dm0644 resources/icon.svg {{ icon-symbolic-dst }}
    install -Dm0644 resources/icon.svg {{ icon-scalable-symbolic-dst }}
    -{{ if rootdir == '' { 'sh tools/yt-dlp-setup.sh' } else { 'true' } }}
    -{{ if rootdir == '' { 'sh tools/restart-applet.sh ' + bin-dst + ' ' + appid + ' ' + replaced-appid } else { 'true' } }}

# Has the panel swap the applet it runs for the installed one, the panel itself left running (`install` ends with it)
restart:
    sh tools/restart-applet.sh {{ bin-dst }} {{ appid }} {{ replaced-appid }}

# Sees that yt-dlp can read YouTube when the applet runs it: adds a JavaScript
# runtime, by its full path, to your yt-dlp configuration if it names none
yt-dlp-setup:
    sh tools/yt-dlp-setup.sh

# Fetches an emoji font the applet can draw in colour into its own fonts, for
# a system whose colour emoji font it can't draw. Only Avestruz reads it
emoji-font-setup:
    sh tools/emoji-font-setup.sh

# Uninstalls installed files
uninstall: _remove-replaced
    rm -f {{ bin-dst }} {{ desktop-dst }} {{ open-desktop-dst }} {{ metainfo-dst }} {{ icon-dst }} {{ icon-symbolic-dst }} {{ icon-scalable-symbolic-dst }}

# What the repository is called where it is mirrored on Nostr (NIP-34): what
# `mirror-nostr` sets it up as, the first time in a checkout, which has no
# nip34.json yet. It is then whoever signs that owns it, and it is announced

nostr-identifier := 'avestruz'
nostr-name := 'Avestruz'
nostr-description := 'Nostr client for the COSMIC desktop: a panel applet. Mirror of github.com/glima/avestruz.'

# What its announcement says besides: where it is mirrored from, its website,
# and the topics it is found under

nostr-source := 'https://github.com/glima/avestruz'
nostr-site := 'https://glima.github.io/avestruz/'
nostr-topics := 'rust cosmic nostr'

# Update Nostr mirrors from origin/main and tags, and their announcement if it changed (requires nak and a signer in NOSTR_SECRET_KEY)
mirror-nostr:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ -z "${NOSTR_SECRET_KEY:-}" ]]; then
        echo 'Missing signer: set NOSTR_SECRET_KEY to anything nak accepts as --sec.' >&2
        exit 1
    fi
    if ! command -v nak >/dev/null 2>&1; then
        echo 'Missing nak; install the Nostr CLI before mirroring.' >&2
        exit 1
    fi
    if [[ ! -f nip34.json ]]; then
        echo 'No nip34.json in this checkout: setting the repository up with nak git init.' >&2
        # Whoever signs owns it. An announcement of theirs that is out
        # there already is taken up; without one, nak chooses the servers.
        owner="$(nak key public </dev/null)"
        # nak keeps nip34.json out of git there, if there is a there.
        mkdir -p "$(git rev-parse --git-path info)"
        nak git init --owner "$owner" --identifier '{{ nostr-identifier }}' --name '{{ nostr-name }}' \
            --description '{{ nostr-description }}' </dev/null
    fi
    # Said to exist, and to be what the justfile says it is: which the push
    # below leaves out, and this leaves alone where it is said already.
    '{{ just_executable() }}' --justfile '{{ justfile() }}' announce-nostr
    git fetch origin --tags
    nak git push --tags --no-announcement origin/main:main

# Announce the repository on Nostr: its name, mirrors, pages and topics (requires nak, a signer in NOSTR_SECRET_KEY, and nip34.json)
announce-nostr:
    #!/usr/bin/env python3
    # The announcement (NIP-34, kind 30617) is made here and not by nak, which
    # keeps no topics, pages or other places to clone from in nip34.json and
    # would announce none. What nip34.json does say is taken from it.
    import json, os, shutil, subprocess, sys

    if not os.environ.get("NOSTR_SECRET_KEY"):
        sys.exit("Missing signer: set NOSTR_SECRET_KEY to anything nak accepts as --sec.")
    if not shutil.which("nak"):
        sys.exit("Missing nak; install the Nostr CLI before announcing.")
    try:
        with open("nip34.json") as config:
            config = json.load(config)
    except FileNotFoundError:
        sys.exit("Missing local nip34.json; `just mirror-nostr` sets this checkout up, and announces it.")

    identifier, name, owner = config["identifier"], config["name"], config["owner"]
    servers = [server.split("://")[-1].strip("/") for server in config["grasp-servers"]]
    decoded = subprocess.run(["nak", "decode", owner], check=True, capture_output=True, text=True).stdout.strip()
    maintainer = json.loads(decoded)["pubkey"] if decoded.startswith("{") else decoded
    source, site = "{{ nostr-source }}", "{{ nostr-site }}"
    tags = [
        ["d", identifier],
        ["name", name],
        ["description", config["description"]],
        ["clone", *(f"https://{server}/{owner}/{identifier}.git" for server in servers), f"{source}.git"],
        ["web", f"https://gitworkshop.dev/{owner}/{servers[0]}/{identifier}", source, site],
        ["relays", *(f"wss://{server}" for server in servers)],
        ["r", config["earliest-unique-commit"], "euc"],
        ["maintainers", maintainer],
        *(["t", topic] for topic in "{{ nostr-topics }}".split()),
        ["alt", f"git repository: {name}"],
    ]
    relays = [f"wss://{server}" for server in servers]

    def announced_on(relay, *asked):
        """The newest announcement `relay` has of the repository, or the one `asked` for by id."""
        asked = asked or ("-k", "30617", "-a", maintainer, "-t", f"d={identifier}")
        try:
            answer = subprocess.run(["nak", "req", *asked, relay], capture_output=True, text=True, timeout=30).stdout
        except subprocess.TimeoutExpired:
            return None
        events = [json.loads(line) for line in answer.splitlines() if line.startswith("{")]
        return max(events, key=lambda event: event["created_at"], default=None)

    # Nothing to sign or send if every server that mirrors it has it as it
    # is to be announced.
    if all((there := announced_on(relay)) and there["tags"] == tags for relay in relays):
        print(f"Announced already as it stands, under: {{ nostr-topics }}. Its page: {tags[4][1]}")
        sys.exit(0)

    # To the servers that mirror it, and where whoever signs writes.
    event = json.dumps({"kind": 30617, "content": "", "tags": tags})
    published = subprocess.run(["nak", "event", "--outbox", *relays], input=event, text=True, stdout=subprocess.PIPE)
    if published.returncode != 0:
        sys.exit(published.returncode)
    announced = json.loads(published.stdout.strip().splitlines()[-1])["id"]

    # A relay that was sent it need not have kept it: each server that
    # mirrors the repository is asked for it back, and says so.
    without = []
    for relay in relays:
        kept = announced_on(relay, "-i", announced)
        print(f"{relay}: {'has the announcement' if kept else 'does NOT have the announcement'}")
        if not kept:
            without.append(relay)
    if without:
        sys.exit(f"Not announced on {', '.join(without)}: what nak said above of publishing there is why.")
    print(f"Announced as {announced}, under: {{ nostr-topics }}. Its page: {tags[4][1]}")

# The kinds of event Avestruz says it handles, which are those it shows
# as something to read: profiles, notes, reposts of either sort, comments,
# highlights, articles, classified listings, ebooks, magazines and their
# issues, websites kept on Nostr and snapshots of them, and video events.
# Not what it only counts (reactions, zaps) or keeps for the account (its
# lists).
handler-kinds := '0 1 6 16 21 22 1111 5128 9802 15128 30023 30402 33953 34235 34236 34609 35128 39731'

# What Avestruz says it is, for where apps are found by what they are: a
# client for reading and writing notes, that plays what they link to and
# zaps; and the desktop it is made for.
handler-topics := 'social media zaps linux cosmic'

# The NIPs Avestruz says it implements: those the guide says what it does
# with (src/guide/protocol.rs), but for the ones it only reads a corner
# of or leaves alone on purpose: 04 (old lists are read, nothing is
# written so), 17 (only the list of relays), 42 (it does not authenticate).
handler-nips := '01 02 05 10 11 13 18 19 21 22 23 25 27 30 37 44 46 50 51 57 65 70 71 84 85 89 92 99 5A'

# Publish what Avestruz says of itself (NIP-89, kind 31990): its name, icon and website, from resources/handler.json, the kinds it handles, what it is, the NIPs it implements, where its source is on Nostr and what opens something in it, to where the signer writes and to RELAYS (requires nak and a signer in NOSTR_SECRET_KEY)
handler *relays:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ -z "${NOSTR_SECRET_KEY:-}" ]]; then
        echo 'Missing signer: set NOSTR_SECRET_KEY to anything nak accepts as --sec.' >&2
        exit 1
    fi
    if ! command -v nak >/dev/null 2>&1; then
        echo 'Missing nak; install the Nostr CLI before publishing.' >&2
        exit 1
    fi
    # Where the `client` tag of a note points is in the source, and is what
    # is published here: by the key it names, under the name it names.
    address="$(grep -oE '31990:[0-9a-f]{64}:[a-z0-9-]+' src/nostr/compose.rs | sort -u)"
    if [[ "$(wc -l <<<"$address")" != 1 || -z "$address" ]]; then
        echo 'src/nostr/compose.rs is to name one handler address, 31990:<key>:<name>.' >&2
        exit 1
    fi
    IFS=: read -r _ owner identifier <<<"$address"
    signer="$(nak key public </dev/null)"
    if [[ "$signer" != "$owner" ]]; then
        echo "The signer is $signer, and notes point to what $owner published: sign as that key, or change the address in src/nostr/compose.rs." >&2
        exit 1
    fi
    said="$(python3 -c 'import json; print(json.dumps(json.load(open("resources/handler.json")), separators=(",", ":"), ensure_ascii=False))')"
    # Publishing it again replaces what is out there: it is kept by its address.
    # What nak says of each relay, as it goes, is on the terminal; the event is kept.
    name="$(python3 -c 'import json; print(json.load(open("resources/handler.json"))["name"])')"
    # What it is to a client that knows no handlers (NIP-31).
    tags=(--tag "alt=NIP-89 handler: $name")
    for kind in {{ handler-kinds }}; do
        tags+=(--tag "k=$kind")
    done
    for topic in {{ handler-topics }}; do
        tags+=(--tag "t=$topic")
    done
    # A NIP is named by where it is written, which is how others name them.
    for nip in {{ handler-nips }}; do
        tags+=(--tag "i=https://github.com/nostr-protocol/nips/blob/master/$nip.md")
    done
    # Its source, as it is announced on Nostr (NIP-34): by the same key,
    # under the name the justfile gives it, and on the first of the
    # servers this checkout mirrors it to, if it is set up to.
    repository="30617:$owner:{{ nostr-identifier }}"
    hint="$(python3 -c 'import json; print("wss://" + json.load(open("nip34.json"))["grasp-servers"][0].split("://")[-1].strip("/"))' 2>/dev/null || true)"
    tags+=(--tag "a=$repository${hint:+;$hint}")
    # Where it runs, and what opens something in it there: a `nostr:` link
    # (NIP-21), which the desktop hands to it once it is installed.
    tags+=(--tag "linux=nostr:<bech32>")
    event="$(nak event --kind 31990 -d "$identifier" "${tags[@]}" --content "$said" --outbox {{ relays }} </dev/null | grep '^{' | tail -n 1)"
    id="$(printf '%s' "$event" | python3 -c 'import json, sys; print(json.load(sys.stdin)["id"])')"
    # A relay that was sent it need not have kept it, and one that was not
    # reached was sent nothing: each relay asked for by name is asked for
    # it back, and it is not said to be published where it is not.
    without=()
    for relay in {{ relays }}; do
        if timeout 30 nak req -i "$id" "$relay" 2>/dev/null </dev/null | grep -q "\"id\":\"$id\""; then
            echo "$relay: has it"
        else
            echo "$relay: does NOT have it"
            without+=("$relay")
        fi
    done
    if (( ${#without[@]} )); then
        echo "Signed as $address ($id), and not on: ${without[*]}. What nak said above of each is why." >&2
        exit 1
    fi
    echo "Published as $address ($id): where nak said so above."
