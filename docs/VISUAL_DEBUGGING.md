# Visual debugging with egui MCP

egui 0.35 added an inspection protocol to eframe and an MCP server that can
inspect, drive, resize, and screenshot a live application. The workbench's
default `agent-inspection` feature enables eframe's `inspection` feature, so no
application code is required.

## One-time setup

Install the MCP server and register it with Codex:

```sh
cargo install egui_mcp --locked
codex mcp add egui -- egui-mcp
```

Restart Codex after adding the server. Confirm it is available with:

```sh
codex mcp list
```

## Run an inspectable application

Set `EGUI_INSPECTION=1` when launching an application built with the default
features:

```sh
EGUI_INSPECTION=1 cargo run -p empire-demo
```

The application listens on `127.0.0.1:5719`. In a headless Linux environment,
run it under Xvfb with software rendering, for example:

```sh
Xvfb :99 -screen 0 1440x1000x24 -nolisten tcp
DISPLAY=:99 EGUI_INSPECTION=1 WGPU_BACKEND=gl LIBGL_ALWAYS_SOFTWARE=1 \
  cargo run -p empire-demo
```

## Agent workflow

Use the MCP tools in an observe, act, verify loop:

1. `attach` to the default inspection port.
2. `query_tree` to find widgets by accessible role and content.
3. `screenshot` to inspect the rendered frame; use `resize` first for a
   deterministic viewport.
4. Prefer accessibility locators when clicking or typing, then verify the
   expected tree state or take another screenshot.

The inspection listener is intended for local development. Only enable it for
applications and sessions that are safe for agent-driven input.
