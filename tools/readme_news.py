"""Puts what is new into README.md, taken from the top of CHANGELOG.md.

    python3 tools/readme_news.py            writes it
    python3 tools/readme_news.py --check    only says whether README.md is up to date; CI asks this

The picture docs/news.webp shows the most important novelty; it also opens the release notes."""
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
BEGIN, END = "<!-- news: made by tools/readme_news.py from CHANGELOG.md -->", "<!-- /news -->"


def versions(text: str) -> list[tuple[str, str, str]]:
    """Number, date and text of every version, the newest first."""
    return re.findall(r"(?ms)^## (\d+\.\d+\.\d+) - (\d{4}-\d\d-\d\d)\n(.*?)(?=^## |\Z)", text)


def first_sentences(text: str, longest: int = 210) -> str:
    """As many whole sentences as fit."""
    out = ""
    for sentence in re.split(r"(?<=[.!?]) (?=[A-Z])", text):
        if out and len(out) + len(sentence) > longest:
            break
        out = f"{out} {sentence}".strip()
    return out if out.endswith((".", "!", "?")) else out + "."


def points(text: str) -> list[tuple[str, str]]:
    """What stands under New: a bold name and the rest."""
    return re.findall(r"(?m)^- (\*\*.+?\*\*) (.+)$", text.split("### Better")[0].split("### Fixed")[0])


def news() -> str:
    all_ = versions((HERE / "CHANGELOG.md").read_text("utf-8"))
    # Versions that only repair something stand below the one they repair
    main = next(n for n, (_, _, text) in enumerate(all_) if points(text))
    number, _, text = all_[main]
    what = text.split("\n", 1)[0]
    lines = [f"## What is new in {number.removesuffix('.0')}", "", what, ""]
    lines += [f"- {title} {first_sentences(rest)}" for title, rest in points(text)]
    lines += [f"- **{v}:** {t.split(chr(10), 1)[0]}" for v, _, t in reversed(all_[:main])]
    lines += ["", f"![Sweep {number}: {what}](docs/news.webp)"]
    lines += ["", "| Before that | |", "|---|---|"]
    lines += [f"| **{v}** | {t.split(chr(10), 1)[0]} |" for v, _, t in all_[main + 1:main + 5]]
    lines += ["", "Everything that was added, improved and fixed in every version stands in the [changelog](CHANGELOG.md)."]
    return "\n".join(lines)


if __name__ == "__main__":
    file = HERE / "README.md"
    old = file.read_text("utf-8")
    head, _, rest = old.partition(BEGIN)
    _, _, tail = rest.partition(END)
    new = f"{head}{BEGIN}\n{news()}\n{END}{tail}"
    if "--check" in sys.argv:
        if new != old:
            sys.exit("README.md does not tell about the newest version: run python3 tools/readme_news.py")
    else:
        file.write_text(new, "utf-8")
