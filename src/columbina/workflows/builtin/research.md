---
name: research
description: 'Find what sources say about a question from several angles, read the best ones, and write an answer with its sources.'
when_to_use: 'Answer a question that needs sources: documents, issue trackers, code, recent changes. Args: {"question": what to find out, "angles": where to look (optional, a list)}.'
---

One searcher for each angle looks for sources, round after round, until two rounds
find nothing new; a reader reads each source, and a writer puts the notes together.
A last agent says what is missing from the answer.

```python
META = {
    "name": "research",
    "description": "Find what sources say about a question from several angles, read the best ones, and write an answer with its sources.",
    "when_to_use": "Answer a question that needs sources. Args: question, angles (optional list).",
    "phases": [
        {
            "title": "Search",
            "detail": "one searcher for each angle, until two rounds find nothing new",
        },
        {"title": "Read", "detail": "one reader for each source"},
        {"title": "Write", "detail": "a writer, and a critic of what is missing"},
    ],
}
SOURCES = {
    "type": "object",
    "properties": {
        "sources": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {"where": {"type": "string"}, "why": {"type": "string"}},
                "required": ["where", "why"],
            },
        }
    },
    "required": ["sources"],
}
NOTES = {
    "type": "object",
    "properties": {
        "claims": {"type": "array", "items": {"type": "string"}},
        "trust": {"type": "string", "enum": ["high", "medium", "low"]},
    },
    "required": ["claims", "trust"],
}
MOST_ANGLES = 8
MOST_ROUNDS = 6
MOST_SOURCES = 40

if (
    not isinstance(args, dict)
    or not isinstance(args.get("question"), str)
    or not args["question"].strip()
):
    raise WorkflowError(
        'give args as {"question": "<what to find out>"}, and "angles" where you want them'
    )
question = args["question"].strip()
angles = args.get("angles") or [
    "official documents",
    "issue trackers and forums",
    "source code",
    "recent changes",
]
if not isinstance(angles, list) or not all(isinstance(one, str) and one.strip() for one in angles):
    raise WorkflowError('angles must be a list of places to look, such as "source code"')
angles = unique(angles)
if len(angles) > MOST_ANGLES:
    log(
        f"only the first {MOST_ANGLES} of {len(angles)} angles are searched; left out: {', '.join(angles[MOST_ANGLES:])}"
    )
    angles = angles[:MOST_ANGLES]

phase("Search")
seen = {}
found = []
dry = 0
turn = 0
while dry < 2 and turn < MOST_ROUNDS:
    turn += 1
    known = "\n".join(f"- {source['where']}" for source in found)
    results = await parallel(
        [
            agent(
                f"Find sources that answer: {question}\nLook at {angle}. Leave out these, which are known:\n{known}",
                label=f"search:{angle}:{turn}",
                schema=SOURCES,
                effort="low",
            )
            for angle in angles
        ]
    )
    new = 0
    for result in results:
        for source in (result or {}).get("sources", []):
            # Against everything seen, never only what was read, or the search never ends.
            if source["where"] not in seen:
                seen[source["where"]] = True
                found.append(source)
                new += 1
    log(f"round {turn}: {new} new sources")
    dry = dry + 1 if new == 0 else 0
if dry < 2:
    log(f"the search stopped after {MOST_ROUNDS} rounds although the last one still found sources")
if len(found) > MOST_SOURCES:
    log(
        f"only the first {MOST_SOURCES} of {len(found)} sources are read; the other {len(found) - MOST_SOURCES} are left out"
    )
    found = found[:MOST_SOURCES]

phase("Read")
notes = await pipeline(
    found,
    lambda source: agent(
        f"Read {source['where']} and write down what it says about: {question}",
        label=f"read:{source['where'][:40]}",
        schema=NOTES,
    ),
)
read = [{"where": source["where"], **note} for source, note in zip(found, notes) if note]

phase("Write")
draft = await agent(
    f"Write an answer to: {question}\nUse these notes, and give the source of each claim:\n{to_json(read)}",
    label="write",
)
missing = await agent(
    f"What is missing from this answer: which angle was not searched, which claim is not checked, which source was not read?\n{draft or ''}",
    label="critic",
)
return {"answer": draft, "missing": missing, "sources": [note["where"] for note in read]}
```
