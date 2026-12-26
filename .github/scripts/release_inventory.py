"""Validate the complete GitHub release inventory before creating or resuming a draft."""
import json
import re
import sys

NUMBER = r"(0|[1-9][0-9]*)"
TAG = re.compile(rf"v{NUMBER}\.{NUMBER}\.{NUMBER}(?:-preview\.([1-9][0-9]*))?")


def check(tag, pages):
    requested = TAG.fullmatch(tag)
    if not requested or not isinstance(pages, list) or not pages:
        raise SystemExit("Invalid release tag or empty GitHub response")
    base = tuple(map(int, requested.groups()[:3]))
    sequence = requested.group(4)
    draft = False
    for page in pages:
        if not isinstance(page, list):
            raise SystemExit("Expected a page of releases")
        for release in page:
            current = release["tag_name"]
            if not isinstance(release["draft"], bool) or not isinstance(release["prerelease"], bool):
                raise SystemExit("Missing release metadata")
            if current == tag:
                if not release["draft"] or draft:
                    raise SystemExit(f"{tag} already published or duplicated")
                if release["prerelease"] != bool(sequence):
                    raise SystemExit(f"{tag} draft belongs to the wrong channel")
                draft = True
                continue
            other = TAG.fullmatch(current)
            if release["draft"] or not other:
                continue
            other_base = tuple(map(int, other.groups()[:3]))
            other_sequence = other.group(4)
            if not other_sequence and not release["prerelease"] and other_base >= base:
                raise SystemExit(f"{current} already covers {tag}")
            if sequence and other_sequence and release["prerelease"]:
                if (other_base, int(other_sequence)) >= (base, int(sequence)):
                    raise SystemExit(f"{current} supersedes {tag}")
    return "draft" if draft else "new"


if __name__ == "__main__":
    print(check(sys.argv[1], json.load(sys.stdin)))
