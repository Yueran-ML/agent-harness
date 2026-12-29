---
name: review
description: 'Review the changes since a base by dimension, and keep only the findings that most of the skeptics fail to refute.'
when_to_use: 'Review the changes of a branch or of a range of commits. Args: {"base": the ref to compare with, "dimensions": what to look for (optional, a list), "votes": skeptics for each finding (optional, 3)}.'
---

A finder for each dimension reads the diff of `base..HEAD`; each finding is then
given to skeptics who try to refute it, and only a finding that more than half of
them uphold is kept. A skeptic that gives no answer counts as one that refutes.

```python
META = {
    "name": "review",
    "description": "Review the changes since a base by dimension, and keep only the findings that most of the skeptics fail to refute.",
    "when_to_use": "Review the changes of a branch or of a range of commits. Args: base (a ref), dimensions (optional list), votes (optional, 3).",
    "phases": [
        {"title": "Find", "detail": "one finder for each dimension"},
        {
            "title": "Verify",
            "detail": "skeptics for each finding; more than half have to uphold it",
        },
    ],
}

FINDINGS = {
    "type": "object",
    "properties": {
        "findings": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "file": {"type": "string"},
                    "line": {"type": "integer"},
                    "claim": {"type": "string"},
                },
                "required": ["file", "line", "claim"],
            },
        }
    },
    "required": ["findings"],
}
VERDICT = {
    "type": "object",
    "properties": {"refuted": {"type": "boolean"}, "why": {"type": "string"}},
    "required": ["refuted", "why"],
}
MOST_DIMENSIONS = 12
MOST_VOTES = 9
MOST_FINDINGS = 60

if not isinstance(args, dict) or not isinstance(args.get("base"), str) or not args["base"].strip():
    raise WorkflowError(
        'give args as {"base": "<the ref to compare with>"}, and "dimensions" or "votes" where you want them'
    )
base = args["base"].strip()
dimensions = args.get("dimensions") or ["correctness", "security", "tests"]
if not isinstance(dimensions, list) or not all(
    isinstance(one, str) and one.strip() for one in dimensions
):
    raise WorkflowError('dimensions must be a list of words such as "correctness"')
dimensions = unique(dimensions)
if len(dimensions) > MOST_DIMENSIONS:
    log(
        f"only the first {MOST_DIMENSIONS} of {len(dimensions)} dimensions are reviewed; left out: {', '.join(dimensions[MOST_DIMENSIONS:])}"
    )
    dimensions = dimensions[:MOST_DIMENSIONS]
votes = args.get("votes", 3)
if isinstance(votes, bool) or not isinstance(votes, int) or votes < 1:
    raise WorkflowError("votes must be a whole number of 1 or more")
if votes > MOST_VOTES:
    log(f"{votes} votes were asked for; each finding gets {MOST_VOTES} skeptics")
    votes = MOST_VOTES


async def verified(finding):
    results = await parallel(
        [
            agent(
                f"Try to refute this finding about the changes of {base}..HEAD: {finding['claim']} "
                f"({finding['file']}:{finding['line']}). Read the code yourself. "
                "Answer refuted=true where you are not sure.",
                label=f"verify:{finding['file']}:{finding['line']}:{n}",
                phase="Verify",
                schema=VERDICT,
                effort="high",
            )
            for n in range(votes)
        ]
    )
    # A vote that failed counts for nothing: more than half of the skeptics have to uphold it.
    upheld = [vote for vote in results if vote and not vote["refuted"]]
    return finding if len(upheld) * 2 > votes else None


phase("Find")
found = await parallel(
    [
        agent(
            f"Review the diff of {base}..HEAD for problems of {dimension}. "
            "Give each problem with its file, its line and what is wrong.",
            label=f"find:{dimension}",
            schema=FINDINGS,
        )
        for dimension in dimensions
    ]
)
for dimension, result in zip(dimensions, found):
    if result is None:
        log(f"the finder of {dimension} gave no answer, so that dimension is not reviewed")
fresh = unique(
    [finding for result in found for finding in (result or {}).get("findings", [])],
    key=lambda finding: (finding["file"], finding["line"], finding["claim"]),
)
log(f"{len(fresh)} findings to verify")
if len(fresh) > MOST_FINDINGS:
    log(
        f"only the first {MOST_FINDINGS} of {len(fresh)} findings are verified; the other {len(fresh) - MOST_FINDINGS} are left out"
    )
    fresh = fresh[:MOST_FINDINGS]

phase("Verify")
kept = await parallel([verified(finding) for finding in fresh])
return [finding for finding in kept if finding]
```
