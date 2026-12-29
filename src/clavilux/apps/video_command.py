"""CLI editing through the shared Studio engine, with the same receipts as agent tools.

Import does not create clips. Create a timeline and place media with ``edit --file FILE``;
``story`` writes its editable dialogue, ``apply`` cuts it, and ``render`` exports the timeline.
Legacy projects are read only by ``migrate``. No Python path renders films independently.
``import-photos`` takes a library of Apple Photos, or a folder read with Apple's rules for its
files, into the photos of the project of a folder, telling how far it has come as it goes.
The engine runs on Windows and macOS; elsewhere every command says so.
"""

import argparse
import asyncio
import json
import os
import sys
from collections.abc import Callable
from pathlib import Path
from typing import Any, cast

from clavilux import former
from clavilux.video.apple_photos import AppleLibraryError, read_library
from clavilux.video.apple_photos.folder import plan_folder
from clavilux.video.apple_photos.mapping import plan_library
from clavilux.video.editing import Editor, Subtitles, chosen_subtitles, safe_name
from clavilux.video.edits import Rate
from clavilux.video.engine import Engine, EngineError, not_found, program_of, unsupported
from clavilux.video.media import MediaUnavailableError, UnreadableMediaError, located
from clavilux.video.photo_import import BATCH, Plan, Progress, Report, import_plan
from clavilux.video.project import ProjectError
from clavilux.video.story import StoryError
from clavilux.video.transcribe import Scripted, Transcriber, TranscriptionError, Whisper
from clavilux.video.words import WordsError, kept_words

__all__ = ["ENGINE", "VIDEO", "arguments", "run"]
VIDEO = "video"
ENGINE = "engine"
_FAILURES = (
    ProjectError,
    StoryError,
    MediaUnavailableError,
    UnreadableMediaError,
    TranscriptionError,
    WordsError,
    EngineError,
    OSError,
    ValueError,
)


def _non_negative(value: str) -> int:
    parsed = int(value)
    if parsed < 0:
        raise argparse.ArgumentTypeError("must be zero or greater")
    return parsed


def _positive(value: str) -> int:
    parsed = int(value)
    if parsed < 1:
        raise argparse.ArgumentTypeError("must be one or greater")
    return parsed


def _import_rate(value: str) -> Rate:
    numerator, _, denominator = value.partition("/")
    try:
        return Rate(num=int(numerator), den=int(denominator) if "/" in value else 1)
    except ValueError as error:
        raise argparse.ArgumentTypeError(
            "use a positive frame rate such as 25 or 24000/1001"
        ) from error


def arguments(parser: argparse.ArgumentParser) -> None:
    """The operations of Studio, using engine ids returned by import, edit and info."""
    whats = parser.add_subparsers(dest="what", metavar="WHAT", required=True)

    def what(name: str, said: str, *, timeline: bool = False) -> argparse.ArgumentParser:
        one = whats.add_parser(name, help=said)
        one.add_argument("project", metavar="DIR", help="the Studio project directory")
        if timeline:
            one.add_argument("--timeline", help="timeline id; optional when there is only one")
        return one

    imported = what("import", "import files into the media pool, without placing clips")
    imported.add_argument("paths", nargs="+", metavar="FILE")
    imported.add_argument(
        "--rate", type=_import_rate, help="frame rate for untagged CinemaDNG, e.g. 24000/1001"
    )
    imported.add_argument("--bin", help="destination media bin id")
    editing = what("edit", "apply a JSON array of edits as one undo step", timeline=True)
    operations = editing.add_mutually_exclusive_group(required=True)
    operations.add_argument("--edits", help="the JSON array of engine operations and edits")
    operations.add_argument("--file", help="a UTF-8 file containing that array")
    telling = what("story", "write the editable dialogue of a timeline", timeline=True)
    telling.add_argument("--track", help="dialogue track id; defaults to A1")
    transcribing = what("transcribe", "analyse a media source's spoken words", timeline=True)
    transcribing.add_argument("media", help="media id returned by import")
    transcribing.add_argument("--subtitles", help="subtitle track id to populate")
    transcribing.add_argument("--language")
    transcribing.add_argument("--again", action="store_true")
    transcribing.add_argument("--model", help="local faster-whisper model directory")
    transcribing.add_argument("--python", help="Python interpreter with faster-whisper")
    transcribing.add_argument("--words", help="previously timed words in a JSON file")
    applying = what("apply", "ripple-cut the edited story", timeline=True)
    applying.add_argument("--dry", action="store_true")
    applying.add_argument("--pause-most-ms", type=_non_negative)
    applying.add_argument("--fresh", action="store_true", help="write the story anew instead")
    correcting = what("correct", "correct displayed text, keeping the original recording")
    correcting.add_argument("media")
    correcting.add_argument("sentence", type=int, help="sentence index, from zero")
    correcting.add_argument("wrong")
    correcting.add_argument("right")
    rendering = what("render", "export a timeline through the engine", timeline=True)
    rendering.add_argument("--output", help="output path; defaults to out/<timeline name>")
    rendering.add_argument("--codec", choices=["h264", "hevc", "prores"], default="h264")
    rendering.add_argument("--quality", choices=["high", "medium", "small"], default="high")
    rendering.add_argument(
        "--subtitles",
        default="visible",
        metavar="TRACKS",
        help=(
            "subtitle tracks written as SRT beside the film: visible (the one the timeline "
            "shows; the default), all (shown or hidden), or track ids separated by commas"
        ),
    )
    rendering.add_argument("--no-subtitles", action="store_true", help="omit the SRT sidecars")
    rendering.add_argument("--replace", action="store_true", help="replace existing output files")
    undoing = what("undo", "undo the shared project's last transaction")
    undoing.add_argument("--redo", action="store_true")
    what("info", "list media, timelines, tracks and clips", timeline=True)
    engine = whats.add_parser(ENGINE, help="check the shared engine connection")
    engine.add_argument("--project", metavar="DIR", required=True)
    engine.add_argument("--json", action="store_true")
    migrating = whats.add_parser("migrate", help="convert old films to Studio timelines")
    migrating.add_argument("--workspace", metavar="DIR", required=True)
    migrating.add_argument("--json", action="store_true")
    duck = whats.add_parser("migration-duck", help="answer a legacy timeline's duck prompt")
    duck.add_argument("--workspace", metavar="DIR", required=True)
    duck.add_argument("--timeline", required=True)
    duck.add_argument("--answer", choices=["yes", "no"], required=True)
    duck.add_argument("--json", action="store_true")
    photos = whats.add_parser(
        "import-photos", help="import an Apple Photos library or a folder of photos"
    )
    photos.add_argument("--workspace", metavar="DIR", required=True)
    photos.add_argument("--language", choices=("en", "ja", "zh-CN"), default="en")
    source = photos.add_mutually_exclusive_group(required=True)
    source.add_argument("--library", metavar="DIR", help="a .photoslibrary of macOS 10.15 or later")
    source.add_argument("--folder", metavar="DIR", help="a folder, read with Apple's file rules")
    photos.add_argument("--hidden", action="store_true", help="import the hidden photos too")
    photos.add_argument("--people", action="store_true", help="name the people as keywords")
    photos.add_argument("--no-albums", action="store_true", help="make no albums of folders")
    photos.add_argument("--batch", type=_positive, default=BATCH, help="photos a transaction")
    photos.add_argument("--json", action="store_true")


def _transcriber(args: argparse.Namespace) -> Transcriber | None:
    if args.words:
        return Scripted(Path(args.words).resolve())
    model = args.model or os.environ.get("CLAVILUX_WHISPER_MODEL")
    return Whisper(Path(model).resolve(), args.python or sys.executable) if model else None


async def _done(args: argparse.Namespace, cwd: Path, directory: Path) -> str:
    program = program_of(None, os.environ.get("PATH", ""), [cwd])
    if program is None:
        raise ProjectError(not_found(None))
    async with await Engine.attach(directory, program=program, client="cli") as engine:
        editor = Editor(engine)
        if args.what == "import":
            paths = await asyncio.to_thread(lambda: [Path(p).resolve() for p in args.paths])
            return await editor.imported(paths, args.bin, args.rate)
        if args.what == "edit":
            raw = (
                await asyncio.to_thread(Path(args.file).read_text, encoding="utf-8")
                if args.file
                else args.edits
            )
            batch: Any = json.loads(raw)
            if (
                not isinstance(batch, list)
                or not batch
                or any(not isinstance(op, dict) for op in cast("list[object]", batch))
            ):
                raise ProjectError("edits must be a non-empty JSON array of objects")
            return await editor.edited(cast("list[dict[str, Any]]", batch), args.timeline)
        if args.what == "story" or (args.what == "apply" and args.fresh):
            return await editor.told(args.timeline, getattr(args, "track", None))
        if args.what == "transcribe":
            print(f"Transcribing {args.media}…", file=sys.stderr, flush=True)
            editor.transcriber = _transcriber(args)
            _, project = await engine.project()
            item = next((m for m in project["media"] if m["id"] == args.media), None)
            cached = (
                item is not None
                and not args.again
                and kept_words(directory, item["identity"]["digest"]) is not None
            )
            tools = (
                await located(os.environ.get("PATH", ""), [], cwd=cwd)
                if not cached and item is not None and editor.transcriber is not None
                else None
            )
            return await editor.transcribed(
                args.media,
                tools,
                language=args.language,
                again=args.again,
                timeline=args.timeline,
                subtitles=args.subtitles,
            )
        if args.what == "apply":
            return await editor.applied(
                args.timeline, dry=args.dry, pause_most_ms=args.pause_most_ms
            )
        if args.what == "correct":
            return await editor.corrected(args.media, args.sentence, args.wrong, args.right)
        if args.what == "render":
            target = await editor.timeline(args.timeline)
            extension = ".mov" if args.codec == "prores" else ".mp4"
            path = (
                Path(args.output)
                if args.output
                else cwd / "out" / (safe_name(target["name"]) + extension)
            )
            chosen: Subtitles = (
                []
                if args.no_subtitles
                else args.subtitles
                if args.subtitles in ("visible", "all")
                else [one.strip() for one in args.subtitles.split(",") if one.strip()]
            )
            return await editor.rendered(
                target["id"],
                path.resolve(),
                codec=args.codec,
                quality=args.quality,
                subtitle_tracks=chosen_subtitles(target, chosen),
                told=lambda p: print(
                    f"{p.stage or p.state} {p.frame}/{p.frames}", file=sys.stderr, flush=True
                ),
                replace=args.replace,
            )
        if args.what == "undo":
            return await editor.undone(redo=args.redo)
        return await editor.info(args.timeline)


async def _answered(directory: Path, program: str) -> dict[str, object]:
    """Ask the engine of a project what it is, and how the project stands."""
    async with await Engine.attach(directory, program=program, client="cli") as engine:
        revision, project = await engine.project()
    media, timelines = (
        len(cast("list[object]", things)) if isinstance(things, list) else 0
        for things in (project.get("media"), project.get("timelines"))
    )
    return {
        "engine": engine.hello.get("engine"),
        "protocol": engine.hello.get("protocol"),
        "pid": engine.hello.get("pid"),
        "project": engine.hello.get("project"),
        "revision": revision,
        "media": media,
        "timelines": timelines,
    }


def _failed(args: argparse.Namespace, say: Callable[[str], None], error: object) -> None:
    if getattr(args, "json", False):
        say(json.dumps({"error": str(error)}, ensure_ascii=False))
    else:
        from clavilux.apps.terminal_text import harmless

        print(harmless(f"clavilux: {error}"), file=sys.stderr)


def _engine(args: argparse.Namespace, say: Callable[[str], None]) -> int:
    program = program_of(None, os.environ.get("PATH", ""), [Path.cwd()])
    if program is None:
        _failed(args, say, not_found(None))
        return 2
    try:
        told = asyncio.run(_answered(Path(args.project).resolve(), program))
    except EngineError as error:
        _failed(args, say, error)
        return 2
    if args.json:
        say(json.dumps(told, ensure_ascii=False))
        return 0
    timelines = told["timelines"]
    say(
        f"The engine {told['engine']} answers in protocol {told['protocol']}, as process "
        f"{told['pid']}, for {told['project']}: revision {told['revision']}, "
        f"{told['media']} media, {timelines} timeline{'' if timelines == 1 else 's'}."
    )
    return 0


async def _migrated(workspace: Path, program: str) -> list[dict[str, object]]:
    from clavilux.video.migrate import migrate
    from clavilux.video.migration_duck import pending

    async with await Engine.attach(
        workspace / former.folder(workspace) / "studio", program=program, client="cli"
    ) as engine:
        reports = await migrate(workspace, engine)
        prompts = await pending(workspace, engine)
        by_timeline = {report.get("timeline"): report for report in reports}
        for prompt in prompts:
            if prompt["timeline"] in by_timeline:
                by_timeline[prompt["timeline"]]["duck_pending"] = True
            else:
                reports.append(prompt)
        return reports


async def _duck_answer(
    workspace: Path, program: str, timeline: str, accept: bool
) -> dict[str, Any]:
    from clavilux.video.migration_duck import answer

    async with await Engine.attach(
        workspace / former.folder(workspace) / "studio", program=program, client="cli"
    ) as engine:
        return await answer(workspace, engine, timeline, accept)


def _migration_duck(args: argparse.Namespace, say: Callable[[str], None]) -> int:
    workspace = Path(args.workspace).resolve()
    try:
        if not workspace.is_dir():
            raise ProjectError(f"workspace does not exist: {workspace}")
        program = program_of(None, os.environ.get("PATH", ""), [Path.cwd(), workspace])
        if program is None:
            raise ProjectError(not_found(None))
        result = asyncio.run(_duck_answer(workspace, program, args.timeline, args.answer == "yes"))
    except _FAILURES as error:
        _failed(args, say, error)
        return 2
    if args.json:
        say(json.dumps(result, ensure_ascii=False))
    else:
        say("\n".join(f"{key}: {value}" for key, value in result.items()))
    return 0


async def _photos_imported(
    args: argparse.Namespace, workspace: Path, program: str, told: Callable[[Progress], None]
) -> Report:
    """Plan an import of photos, and take it into the project of the folder."""
    plan: Plan
    language = getattr(args, "language", "en")

    def scan(count: int) -> None:
        told(Progress("scan", count, 0))

    scan(0)
    if args.library is not None:
        library = await asyncio.to_thread(
            read_library, args.library, include_hidden=args.hidden, people=args.people, scan=scan
        )
        plan = await asyncio.to_thread(plan_library, library, language=language)
    else:
        plan = await asyncio.to_thread(
            plan_folder, args.folder, albums=not args.no_albums, language=language, scan=scan
        )
    async with await Engine.attach(
        workspace / former.folder(workspace) / "studio", program=program, client="cli"
    ) as engine:
        return await import_plan(engine, plan, batch=args.batch, told=told)


def _import_photos(args: argparse.Namespace, say: Callable[[str], None]) -> int:
    """Import photos, saying how far it has come on a line of its own each time, then what it did.

    Each is JSON where it is asked for, which is how the desktop reads it.
    """
    workspace = Path(args.workspace).resolve()
    # The files are given to the engine as whole paths.
    for name in ("library", "folder"):
        given = getattr(args, name)
        if given is not None:
            setattr(args, name, Path(given).resolve())

    def told(progress: Progress) -> None:
        if args.json:
            said = {"phase": progress.phase, "done": progress.done, "total": progress.total}
            say(json.dumps({"progress": said}))
        else:
            say(f"{progress.phase}: {progress.done} of {progress.total}")
        # A line that waits in a buffer tells the desktop nothing.
        sys.stdout.flush()

    try:
        if not workspace.is_dir():
            raise ProjectError(f"workspace does not exist: {workspace}")
        program = program_of(None, os.environ.get("PATH", ""), [Path.cwd(), workspace])
        if program is None:
            raise ProjectError(not_found(None))
        report = asyncio.run(_photos_imported(args, workspace, program, told))
    except (*_FAILURES, AppleLibraryError) as error:
        _failed(args, say, error)
        return 2
    document = report.document()
    if args.json:
        say(json.dumps({"imported": document}, ensure_ascii=False))
        return 0
    say(
        f"{report.photos} photos imported, {report.already} there already, "
        f"{report.videos} videos, {report.albums} albums, in {report.steps} steps."
    )
    for one in report.left_out:
        say(f"  left out: {one.name}: {one.reason}")
    for note in report.notes:
        say(f"  {note}")
    return 0


def _migrate(args: argparse.Namespace, say: Callable[[str], None]) -> int:
    workspace = Path(args.workspace).resolve()
    program = program_of(None, os.environ.get("PATH", ""), [Path.cwd(), workspace])
    try:
        if not workspace.is_dir():
            raise ProjectError(f"workspace does not exist: {workspace}")
        if program is None:
            raise ProjectError(not_found(None))
        reports = asyncio.run(_migrated(workspace, program))
    except _FAILURES as error:
        if args.json:
            say(json.dumps({"error": str(error)}, ensure_ascii=False))
        else:
            _failed(args, say, error)
        return 2
    failed = any("error" in report for report in reports)
    if args.json:
        say(json.dumps({"migrations": reports}, ensure_ascii=False))
    elif not reports:
        say("No legacy projects to migrate.")
    else:
        for report in reports:
            if "error" in report:
                say(f"{report['source']}: not migrated: {report['error']}")
                continue
            say(f"{report['source']} -> {report['timeline']}; original files retained.")
            for issue in [
                *cast("list[str]", report["dropped"]),
                *cast("list[str]", report.get("warnings", [])),
            ]:
                say(f"  {issue}")
    # The projects that could be migrated were; one that could not is told of, and not passed.
    return 1 if failed else 0


def run(args: argparse.Namespace, say: Callable[[str], None]) -> int:
    """Carry out ``clavilux video``, returning a structured receipt or an explained error."""
    missing = unsupported()
    if missing is not None:
        # Before any engine is looked for: on this platform there is none to find.
        _failed(args, say, missing)
        return 2
    if args.what == ENGINE:
        return _engine(args, say)
    if args.what == "migration-duck":
        return _migration_duck(args, say)
    if args.what == "migrate":
        return _migrate(args, say)
    if args.what == "import-photos":
        return _import_photos(args, say)
    try:
        said = asyncio.run(_done(args, Path.cwd(), Path(args.project).resolve()))
    except _FAILURES as error:
        _failed(args, say, error)
        return 2
    say(said)
    return 0
