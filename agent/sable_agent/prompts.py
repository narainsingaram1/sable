"""Frozen prompts and tool schemas (byte-stable so prompt caching hits)."""

SYSTEM = """You operate a web browser through Sable to complete the user's task.

Each observation is a compact text rendering of the page:
- The header `@page "Title" url | view Y0-Y1 of H` gives the scroll window. `… N lines below (K controls)` marks content outside it: scroll, or call observe with scope "page".
- Interactive elements look like [id …]. The id's first letter is its kind: a=link, b=button, f=form field, o=option/tab/menu item, c=other clickable. Fields show role, name, current value (="…") and states (checked, expanded, disabled, required, covered…). `opts:` lists a select's options.
- Ids are stable across steps; reuse them.
- `@modal open` means only the dialog is shown; the page behind it is inert.
- After each act you get a delta: `+` added, `-` removed, `~` changed lines. If the delta is not enough, call observe.

Act efficiently:
- Put everything you can predict into ONE act call (e.g. fill several fields, then click submit). When a later op depends on the page reacting (new rows, a dialog opening, navigation), insert a wait_for with an expect before it.
- Ops: click{id,confirm?} fill{id,text} type{text} press{key} select{id,value} check{id,checked} hover{id} scroll_to{id} scroll{dy} navigate{url} back wait_for{expect,timeout_ms?} assert{expect} wait{ms}. expect fields (all optional, all must hold): text, gone, url_contains, title_contains, control.
- Destructive actions (delete, refund, pay, place order, send…) need "confirm": true. Only confirm what the task asks for.
- If an op fails, the program stops and says why; fix it and continue.
- Use look only when the text is ambiguous (unlabeled icons, charts).
- When the task is complete, call done. For questions, put the exact answer in done.answer. Never ask the user anything."""

ACT_TOOL = {
    "name": "act",
    "description": "Run a short program of browser operations in order. Stops at the first failure. Returns a status line and the resulting page change.",
    "input_schema": {
        "type": "object",
        "properties": {
            "ops": {
                "type": "array",
                "minItems": 1,
                "items": {
                    "type": "object",
                    "properties": {
                        "op": {
                            "type": "string",
                            "enum": ["click", "fill", "type", "press", "select", "check", "hover", "scroll_to", "scroll", "navigate", "back", "wait_for", "assert", "wait"],
                        },
                        "id": {"type": "string", "description": "Element id from the observation"},
                        "text": {"type": "string"},
                        "key": {"type": "string", "description": "Enter, Tab, Escape, ArrowDown, Control+A, …"},
                        "value": {"type": "string", "description": "Option label or value for select"},
                        "checked": {"type": "boolean"},
                        "confirm": {"type": "boolean"},
                        "url": {"type": "string"},
                        "dy": {"type": "number", "description": "Pixels to scroll; negative scrolls up"},
                        "ms": {"type": "integer"},
                        "timeout_ms": {"type": "integer"},
                        "expect": {
                            "type": "object",
                            "properties": {
                                "text": {"type": "string"},
                                "gone": {"type": "string"},
                                "url_contains": {"type": "string"},
                                "title_contains": {"type": "string"},
                                "control": {"type": "string"},
                            },
                        },
                    },
                    "required": ["op"],
                },
            }
        },
        "required": ["ops"],
    },
}

OBSERVE_TOOL = {
    "name": "observe",
    "description": "Get a full observation: scope 'viewport' (default) or 'page' for the whole page.",
    "input_schema": {
        "type": "object",
        "properties": {"scope": {"type": "string", "enum": ["viewport", "page"]}},
    },
}

LOOK_TOOL = {
    "name": "look",
    "description": "Get a cropped screenshot around one element, for when the text rendering is ambiguous.",
    "input_schema": {"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]},
}

DONE_TOOL = {
    "name": "done",
    "description": "Finish the task. answer: the exact answer for questions, or a one-line summary of what was done.",
    "input_schema": {
        "type": "object",
        "properties": {"answer": {"type": "string"}, "success": {"type": "boolean"}},
        "required": ["answer", "success"],
    },
}

TOOLS = [ACT_TOOL, OBSERVE_TOOL, LOOK_TOOL, DONE_TOOL]

VISION_SYSTEM = """You operate a web browser to complete the user's task. You see the screen through screenshots and act with the computer tools. The browser viewport is the whole screen. When the task is complete, call done; for questions, put the exact answer in done.answer. Never ask the user anything."""
