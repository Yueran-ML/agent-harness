---
name: migrate
description: 'Change every place that uses an old interface to the new one, each in a worktree of its own, and check each change.'
when_to_use: 'Move many places from one interface to another. Args: {"old": the old interface, "new": the new one, "how": how to change a use (optional), "most": how many places in one run (optional, 40)}.'
---

A finder lists the places that use the old interface; an agent changes each place in
a worktree of its own, and a checker looks at each change. The worktrees of the
changes are kept, so that a person merges what was checked.

```python
META = {
    "name": "migrate",
    "description": "Change every place that uses an old interface to the new one, each in a worktree of its own, and check each change.",
    "when_to_use": "Move many places from one interface to another. Args: old, new, how (optional), most (optional, 40).",
    "phases": [
        {"title": "Find", "detail": "list the places"},
        {"title": "Change", "detail": "one agent in a worktree for each place"},
        {"title": "Check", "detail": "one checker for each change"},
    ],
}
PLACES = {
    "type": "object",
    "properties": {
        "places": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {"file": {"type": "string"}, "what": {"type": "string"}},
                "required": ["file", "what"],
            },
        }
    },
    "required": ["places"],
}
DONE = {
    "type": "object",
    "properties": {
        "changed": {"type": "boolean"},
        "summary": {"type": "string"},
        "worktree": {"type": "string"},
    },
    "required": ["changed", "summary", "worktree"],
}
VERDICT = {
    "type": "object",
    "properties": {"ok": {"type": "boolean"}, "why": {"type": "string"}},
    "required": ["ok", "why"],
}

if not isinstance(args, dict) or not all(
    isinstance(args.get(key), str) and args[key].strip() for key in ["old", "new"]
):
    raise WorkflowError(
        'give args as {"old": "<the old interface>", "new": "<the new one>"}, and "how" or "most" where you want them'
    )
old = args["old"].strip()
new = args["new"].strip()
how = args.get("how") or ""
if not isinstance(how, str):
    raise WorkflowError("how must be text that says how to change a use")
most = args.get("most", 40)
if isinstance(most, bool) or not isinstance(most, int) or most < 1:
    raise WorkflowError("most must be a whole number of 1 or more")

phase("Find")
listed = await agent(
    f"List every place in this project that uses {old}: the file, and what the use is.",
    label="find",
    schema=PLACES,
)
if listed is None:
    log("the finder gave no answer, so no place is changed")
places = (listed or {}).get("places", [])
if len(places) > most:
    log(f"{len(places) - most} places are left for a later run: only the first {most} are changed")
    places = places[:most]


async def migrated(place):
    done = await agent(
        f"In {place['file']}, change this use of {old} to {new}: {place['what']}. "
        f"{how} Change nothing else, and run the tests of that file. "
        "Give the path of your worktree as worktree.",
        label=f"change:{place['file']}",
        phase="Change",
        isolation="worktree",
        schema=DONE,
    )
    if not done or not done["changed"]:
        return None
    verdict = await agent(
        f"Check the change of {place['file']} from {old} to {new} in the worktree "
        f"{done['worktree']}: {done['summary']}. Answer ok=false where anything is wrong or unsure.",
        label=f"check:{place['file']}",
        phase="Check",
        schema=VERDICT,
        effort="high",
    )
    return {
        "file": place["file"],
        "summary": done["summary"],
        "worktree": done["worktree"],
        "ok": bool(verdict and verdict["ok"]),
    }


results = await parallel([migrated(place) for place in places])
return [result for result in results if result]
```
