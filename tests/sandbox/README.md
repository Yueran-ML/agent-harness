# Docker Desktop release checks

Before release, run the mount checks on **both Windows and macOS** with Docker Desktop
set to Linux containers. Enable file sharing for the temporary directory. Record the OS,
Docker Desktop version and pytest result in the release notes.

Pull `debian:bookworm-slim` and `busybox` first. In PowerShell set
`$env:CLAVILUX_REQUIRE_DOCKER = '1'`. On macOS run `export CLAVILUX_REQUIRE_DOCKER=1`.
From the repository root run

```
uv run pytest tests/sandbox/test_docker_real.py -k "mounted_project_with_spaces_and_unicode or a_command_runs_in_the_working_directory"
```

Both tests must pass. They cover working directory mapping and reading and writing files
in a project whose path contains spaces and Chinese characters. A missing engine or image
must fail the check.
