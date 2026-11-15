#!/usr/bin/env bash
# Build one .docx per markdown source in md/ into docx/, with the same
# pipeline and layout as ao-pkmg/docs/patent: pandoc with the .orig
# layout reference (Arial/A4/CONFIDENTIAL banner), orphan-media strip,
# cover transplant (add-cover.py, retitled per document), house-styled
# tables (fix-tables.py), and Word front matter (add-frontmatter.py:
# TOC, tables-of, update-fields-on-open).
#
# Layout template: docx/ao-docs.orig.docx (a copy of the ao-pkmg
# diligence .orig — the cover text is rewritten per document below).
set -euo pipefail
cd "$(dirname "$0")"

# Shared doc utilities — single source in ao-ao/docs (a sibling checkout from
# op/<x>, else ../op/ao/docs from cl/<x> or in/<x>); override with
# AO_DOCS_UTILS if the layout differs.
UTILS="${AO_DOCS_UTILS:-$(pwd)/../../ao/docs}"
[ -n "${AO_DOCS_UTILS:-}" ] || [ -d "$UTILS" ] || UTILS="$(pwd)/../../../op/ao/docs"

ORIG=docx/ao-docs.orig.docx

# THE README IS A DOCUMENT TOO (user-asked 2026-09-18: README offered no
# docx): the repository's README.md gets its docx and pdf twins like every
# document under md/, unless md/README.md exists and takes the name.
srcs=(md/*.md)
[ -f ../README.md ] && [ ! -f md/README.md ] && srcs+=(../README.md)
# ONE DOCUMENT (2026-09-18: the GUI's markdown editor rebuilds the twins of
# the document just saved): `build-docx.sh <stem>` builds that one alone.
if [ -n "${1:-}" ]; then
  if [ -f "md/$1.md" ]; then srcs=("md/$1.md")
  elif [ "$1" = README ] && [ -f ../README.md ]; then srcs=(../README.md)
  else echo "no document md/$1.md" >&2; exit 2; fi
fi
for src in "${srcs[@]}"; do
  base=$(basename "$src" .md)
  out="docx/$base.docx"

  # Title/abstract: YAML frontmatter (title/subtitle) if present, else a
  # leading **bold** title line (+ *italic* subtitle), else the first "# "
  # heading + first prose paragraph. YAML frontmatter is stripped before
  # pandoc (-f gfm would render it as body text).
  meta=$(python3 - "$src" md/.build.tmp.md <<'PY'
import re, sys
src, tmp = sys.argv[1], sys.argv[2]
text = open(src).read()
lines = text.splitlines()
title = abstract = None
body = text
if lines and lines[0].strip() == "---":
    try:
        end = next(i for i in range(1, len(lines)) if lines[i].strip() == "---")
        fm = {}
        for l in lines[1:end]:
            if ":" in l:
                k, v = l.split(":", 1)
                fm[k.strip()] = v.strip()
        title = fm.get("title")
        abstract = fm.get("subtitle")
        body = "\n".join(lines[end + 1:])
    except StopIteration:
        pass
if title is None:
    for l in lines:
        t = l.strip()
        if not t:
            continue
        m = re.fullmatch(r"\*\*(.+)\*\*", t)
        if m:
            title = m.group(1)
        break
    if title is not None:
        for l in lines[1:]:
            t = l.strip()
            m = re.fullmatch(r"\*([^*].*)\*", t)
            if m:
                abstract = m.group(1)
                break
            if t and not t.startswith("**"):
                break
if title is None:
    title = next((l[2:].strip() for l in lines if l.startswith("# ")), "Untitled")
if abstract is None:
    para, in_body = [], False
    for l in lines:
        if l.startswith("# "):
            in_body = True
            continue
        if not in_body:
            continue
        t = l.strip()
        if not t:
            if para:
                break
            continue
        if t.startswith(("#", ">", "|", "```", "<!--", "![", "---")):
            if para:
                break
            continue
        para.append(t)
    abstract = " ".join(para)
def clean(s):
    s = re.sub(r"[*_`]", "", s)
    s = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", s)
    return s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
title = clean(title)
abstract = clean(abstract or title)
if len(abstract) > 240:
    abstract = abstract[:240].rsplit(" ", 1)[0] + " …"
open(tmp, "w").write(body)
print(title)
print(abstract)
PY
)
  title=$(printf '%s\n' "$meta" | sed -n 1p)
  abstract=$(printf '%s\n' "$meta" | sed -n 2p)
  slug=$(printf '%s' "$base" | tr '[:lower:]' '[:upper:]')

  # SCRIPTS (user-ruled 2026-09-18): a fenced block is a script; its
  # label rides on the fence line (```bash {label="…"}, read by
  # gfm+attributes) and scripts.lua carries it into the docx, where
  # add-frontmatter.py captions and lists it.
  ( cd md && pandoc ".build.tmp.md" \
      --reference-doc="../$ORIG" --resource-path=.:.. -f gfm+attributes \
      --lua-filter="$UTILS/scripts.lua" \
      -o "../$out" )
  # why-we-win docs additionally ship as a slide deck. Preferred:
  # gen-deck.py COMPOSES the deck (title slide, distilled bullets,
  # tables, continuation slides) on the branded pptx/reference.pptx
  # template (python-pptx). Fallback without python-pptx or a
  # reference: pandoc's mechanical H2-per-slide conversion.
  case "$base" in *why-we-win*)
    mkdir -p pptx
    # template = pptx/reference.pptx, or any committed branded deck that
    # is not a generated output (no matching md source)
    TPL=""
    if [ -f pptx/reference.pptx ]; then TPL=pptx/reference.pptx
    else
      for cand in pptx/*.pptx; do
        [ -f "$cand" ] || continue
        [ -f "md/$(basename "$cand" .pptx).md" ] && continue
        TPL="$cand"; break
      done
    fi
    if [ -f "$UTILS/gen-deck.py" ] && python3 -c 'import pptx' 2>/dev/null; then
      python3 "$UTILS/gen-deck.py" "$src" "${TPL:-DEFAULT}" "pptx/$base.pptx"
    else
      ( cd md && pandoc ".build.tmp.md" -f gfm --slide-level=2 \
          --metadata title="$title" -o "../pptx/$base.pptx" )
    fi
    echo "built pptx/$base.pptx" ;;
  esac
  rm -f md/.build.tmp.md
  "$UTILS/strip-orphan-media.py" "$out"
  "$UTILS/add-cover.py" "$ORIG" "$out" \
    "{{TITLE}}=$title" \
    "{{ABSTRACT}}=$abstract" \
    "{{DATE}}=$(LC_ALL=C date +'%B %Y')" \
    "{{DOCID}}=AO · DOCS · $slug"
  # THE PAGE HEADER IS THE DOCUMENT'S OWN (2026-09-17). The layout
  # template is a copy of the ao-pkmg patent diligence, and the cover was
  # rewritten per document while the header was not — so every document in
  # the fleet carried "AO-INPK — Patent Diligence · Confidential" on every
  # page, naming the wrong document and stamping a confidentiality claim
  # that was not its own.
  "$UTILS/set-header.py" "$out" "$title" 'aomation — AO suite internal documentation'
  "$UTILS/fix-tables.py" "$out"
  "$UTILS/add-frontmatter.py" "$out"
  echo "built $out"
  # THE PDF TWIN (user-ruled 2026-09-18: "ship a pdf twin"): the same
  # document as pages, built here once — LibreOffice headless, a private
  # profile so parallel builds never queue on the profile lock — so a
  # reader needs no converter and the family GUI serves the file as it
  # is. Where soffice is absent the twin is skipped and said so; the GUI
  # then converts on demand as before.
  mkdir -p pdf
  if command -v soffice >/dev/null 2>&1; then
    if soffice -env:UserInstallation="file://$(pwd)/.soffice-profile" --headless \
         --convert-to pdf --outdir pdf "$out" >/dev/null 2>&1 && [ -f "pdf/$base.pdf" ]; then
      echo "built pdf/$base.pdf"
    else
      echo "pdf/$base.pdf NOT built (soffice failed)"
    fi
  else
    echo "pdf/$base.pdf NOT built (soffice absent)"
  fi
done
rm -rf .soffice-profile

echo "docx set built"
