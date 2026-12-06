# Publish checklist — ebookit (PREPARE ONLY, do NOT execute)
# Run these steps the moment the GitHub account flag lifts.
# Boss order 6/12/2026 07:18: NO public GitHub steps until the flag lifts.

## 0. Preconditions
- [ ] GitHub flag lifted (main chat confirms repos are public-visible again).
- [ ] Local commit exists on branch `main` (see git log below for the hash).
- [ ] Final binary hash matches the audited binary (see REPORT.md hash trail).

## 1. Create the repo (NO owner prefix — `gh repo create creatorops-studio/ebookit` 404s on /users/)
```sh
cd ~/workspace/creatorops-ai-software/free/ebookit
gh repo create ebookit --public --description "ebookit — Calibre for AI Agents: Build a valid EPUB 3 e-book from one JSON spec. Skip hand-written Pandoc scripts and metadata files — get a validated e-book in one command with 3.3x fewer tokens. Offline, fast, and free." --homepage https://creatorops-studio.com
git remote -v   # CHECK: origin is often missing after create — add manually if so:
# git remote add origin https://github.com/creatorops-studio/ebookit.git
```

## 2. Push (branch must be `main`; `git init` defaults to `master`)
```sh
git branch -m master main   # only if needed
git push -u origin main
```

## 3. Topics (20) — via the topics endpoint with --input JSON file.
## A repo PATCH with --field topics does NOT apply; -f names='[...]' gets 422.
```sh
cat > /tmp/ebookit-topics.json <<'EOF'
{"names": ["rust", "cli", "epub", "ebook", "ebook-converter", "markdown-to-epub", "mcp", "ai-agents", "calibre-alternative", "epub3", "epub-validator", "offline", "open-source", "pandoc-alternative", "publishing", "ebook-builder", "xhtml", "self-publishing", "command-line-tool", "ebookit"]}
EOF
gh api repos/creatorops-studio/ebookit/topics --method PUT --input /tmp/ebookit-topics.json
```

## 4. Release v0.1.0 (asset keeps the binary's basename — the `#name` rename does not take effect in this gh version)
```sh
gh release create v0.1.0 target/release/ebookit --title "v0.1.0" --notes "First release: Markdown/HTML to valid EPUB 3, validate, metadata, extract, MCP server. Offline, MIT."
```

## 5. Install verification (use CARGO_NET_GIT_FETCH_WITH_CLI=true if cargo install --git 401s through the proxy; set CARGO_TARGET_DIR + CARGO_HOME outside /tmp)
```sh
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR=~/tmp/cargo-verify/ebookit-target CARGO_HOME=~/tmp/cargo-verify/ebookit-home
export CARGO_NET_GIT_FETCH_WITH_CLI=true
cargo install --git https://github.com/creatorops-studio/ebookit
ebookit --version
ebookit validate <a built sample EPUB>
```

## 6. Metadata verification (BOTH methods; unauthenticated curl may hit the 60/hour shared-IP rate limit — retry later, gh api is authoritative)
```sh
gh api repos/creatorops-studio/ebookit --jq '{description, homepage, license: .license.spdx_id, default_branch, stargazers_count, visibility}'
curl -s https://api.github.com/repos/creatorops-studio/ebookit | head -20
curl -sI https://github.com/creatorops-studio/ebookit/releases/download/v0.1.0/ebookit | head -3
```
Check: description == README hook verbatim, homepage == https://creatorops-studio.com (field `.homepage`, NEVER `.homepageUrl`), license MIT, branch main, release asset downloads (200).
