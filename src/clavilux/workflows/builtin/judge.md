---
name: judge
description: 'Have several agents attempt a task from different angles, have a panel score every attempt against criteria, and graft the best ideas of the others onto the winner.'
when_to_use: 'A design, text or patch proposal worth comparing across multiple answers. No files are changed. Args: {"task": what to do, "attempts": how many tries (optional, 3), "criteria": what a good answer has (optional, a list)}.'
---

Independent attempts from different angles run in parallel. A panel of judges
scores each attempt against the criteria; the attempt with the best mean score is
the base, and a last agent grafts onto it the best ideas of the others.

```python
META = {
    "name": "judge",
    "description": "Have several agents attempt a task from different angles, have a panel score every attempt against criteria, and graft the best ideas of the others onto the winner.",
    "when_to_use": "A task with many good answers, where the best one is worth several tries. Args: task, attempts (optional, 3), criteria (optional list).",
    "phases": [
        {"title": "Attempt", "detail": "independent attempts from different angles"},
        {"title": "Score", "detail": "a panel of judges scores each attempt against the criteria"},
        {"title": "Graft", "detail": "the best ideas of the others grafted onto the winner"},
    ],
}
ATTEMPT = {
    "type": "object",
    "properties": {"answer": {"type": "string"}, "approach": {"type": "string"}},
    "required": ["answer", "approach"],
}
SCORE = {
    "type": "object",
    "properties": {
        "score": {"type": "integer", "minimum": 0, "maximum": 10},
        "strengths": {"type": "array", "items": {"type": "string"}},
        "why": {"type": "string"},
    },
    "required": ["score", "strengths", "why"],
}
ANGLES = [
    "the most direct way",
    "the most careful way, that handles every edge case",
    "the simplest way that could work",
    "a way that the others would not try",
    "the way that is easiest to maintain",
    "the way that changes the least",
    "the way an expert of the field would expect",
    "the way that is fastest when it runs",
]
JUDGES = 3

if not isinstance(args, dict) or not isinstance(args.get("task"), str) or not args["task"].strip():
    raise WorkflowError(
        'give args as {"task": "<what to do>"}, and "attempts" or "criteria" where you want them'
    )
task = args["task"].strip()
attempts = args.get("attempts", 3)
if isinstance(attempts, bool) or not isinstance(attempts, int) or attempts < 2:
    raise WorkflowError("attempts must be a whole number of 2 or more")
if attempts > len(ANGLES):
    log(f"{attempts} attempts were asked for; {len(ANGLES)} are made, one for each angle")
    attempts = len(ANGLES)
criteria = args.get("criteria") or ["correct", "complete", "simple"]
if not isinstance(criteria, list) or not all(
    isinstance(one, str) and one.strip() for one in criteria
):
    raise WorkflowError('criteria must be a list of what a good answer has, such as "correct"')

phase("Attempt")
tried = await parallel(
    [
        agent(
            "Only propose a solution. Do not edit files or run commands that change them. "
            f"Task: {task}\nTake {ANGLES[n]}, and work on your own. "
            "If code changes are needed, include the full patch in the answer. "
            "Give your whole answer as answer, and how you went about it as approach.",
            label=f"attempt:{n + 1}",
            schema=ATTEMPT,
        )
        for n in range(attempts)
    ]
)
done = [
    {"number": n + 1, "answer": one["answer"], "approach": one["approach"]}
    for n, one in enumerate(tried)
    if one
]
if len(done) < len(tried):
    log(f"{len(tried) - len(done)} of {len(tried)} attempts gave no answer and are not scored")
if not done:
    return {"answer": None, "best": None, "scores": {}, "why": "no attempt gave an answer"}

phase("Score")
marks = await parallel(
    [
        agent(
            "Review the proposal only. Do not change files or apply patches. "
            f"Score this attempt at the task: {task}\nScore it from 0 to 10 against these criteria: "
            f"{', '.join(criteria)}. Name its strengths that another attempt could take over.\n"
            f"The attempt ({attempt['approach']}):\n{attempt['answer']}",
            label=f"score:{attempt['number']}:{judge + 1}",
            schema=SCORE,
            effort="high",
        )
        for attempt in done
        for judge in range(JUDGES)
    ]
)
scores = {}
strengths = {}
for index, mark in enumerate(marks):
    number = done[index // JUDGES]["number"]
    if mark:
        scores[number] = scores.get(number, []) + [mark["score"]]
        strengths[number] = strengths.get(number, []) + mark["strengths"]
failed = len([mark for mark in marks if not mark])
if failed:
    log(f"{failed} of {len(marks)} scores were not given and count for nothing")
means = {number: sum(given) / len(given) for number, given in scores.items()}
if not means:
    log("no judge gave a score, so the first attempt is taken as it is")
best = max(done, key=lambda attempt: means.get(attempt["number"], -1))

phase("Graft")
others = [
    {"approach": attempt["approach"], "strengths": unique(strengths.get(attempt["number"], []))}
    for attempt in done
    if attempt["number"] != best["number"]
]
final = best["answer"]
if others:
    grafted = await agent(
        "Return a proposal only. Do not edit files or apply patches. "
        f"This is the best attempt at the task: {task}\n{best['answer']}\n"
        "Graft onto it the best ideas of these other attempts where they make it better, "
        f"and change nothing else. Give the whole improved answer.\n{to_json(others)}",
        label="graft",
    )
    if grafted:
        final = grafted
    else:
        log("the grafting agent gave no answer, so the best attempt is returned as it is")
return {
    "answer": final,
    "best": best["number"],
    "scores": {str(number): mean for number, mean in means.items()},
}
```
