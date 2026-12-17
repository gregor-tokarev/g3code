"""Extract plain UI labels and simple templates from a pingdotgg/t3code checkout.

Source: apps/web/src/i18n/translations at 4dc9050a32cbc5c67b8919e01593ed6aeee0be7b
Copyright (c) 2026 T3 Tools Inc. MIT license, see ../../LICENSE.
Usage: python3 assets/i18n/import.py /path/to/t3code
"""
import json
import re
import sys
from pathlib import Path

source = Path(sys.argv[1]) / "apps/web/src/i18n/translations"
target = Path(__file__).parent

# The upstream catalog is flat and includes search aliases. Exclude strings
# for removed features, keeping browser/device media and diagnostic snapshots.
excluded = re.compile(
    r"\b(?:voices?|mic|microphones?|dictat\w+|speech|transcrib\w*|transcription\w*|aloud|tts)\b"
    r"|read from here|(?:resume|stop) reading|skip code blocks|word timing|spoken word"
    r"|hold to talk|tap to start, tap to stop|record while held|record ten seconds"
    r"|vocabulary hints|after you stop,|playback speed\.|no audio was recorded"
    r"|silence (?:itself|filtering|detector)|filler words|correction cue|cleanup model"
    r"|spoken corrections|scratch that|add an alias for|^(?:shared |project |your )?dictionary$"
    r"|^misspelling$|model.*(?:fixed language|detects the language)|Handy’s reference"
    r"|speak any language|translate to english|browse models by language"
    r"|snapshots?\b|gnome extension|app text|capture (?:the window|a window|access|helper"
    r"|setup|settings|effects|flash|shortcut|animations|sound|needs attention|is ready)"
    r"|capturing windows|captured (?:windows?|app)|automatic capture|window capture"
    r"|choose a window|^test capture|^manage capture|^allow capture|^enable capture",
    re.IGNORECASE,
)
retained = {
    "Snapshot the preview page",
    "Could not read relay agent activity snapshot.",
    "Could not read relay agent activity snapshot:",
    "Relay agent activity snapshot timed out.",
    "Refresh telemetry snapshot",
}


def branded(text):
    # The account confirmation domain belongs to the upstream service.
    return re.sub(r"t3(?!\.chat)", "g3", text.replace("T3", "G3"))


def plain(message):
    if isinstance(message, str):
        return message
    if not isinstance(message, list):
        return None
    chunks = []
    for part in message:
        if isinstance(part, str):
            chunks.append(part)
        elif isinstance(part, list) and len(part) == 1 and isinstance(part[0], str):
            chunks.append("{" + part[0] + "}")
        elif isinstance(part, dict) and part.get("v") == "v" and isinstance(part.get("i"), int):
            chunks.append("{" + str(part["i"]) + "}")
        else:
            return None  # Rich text, plural forms and nested markup need a renderer.
    return "".join(chunks)


# Several English labels have different translations in different contexts.
# Retain the settings and desktop confirmation variants explicitly.
settings_ids = {
    "Cancel": "744985ab3a0d1e4e",
    "Hold": "3f661cf6f276edfa",
    "Direct": "f636a06002e8be68",
}
# Released T3 Code 0.1.15 uses thread.copyReference for PRs and threads.
# The later checkout uses it for panel references as well.
copy_thread_labels = {
    "de": "Pull Request: Link oder Thread kopieren",
    "es": "Pull request: copiar enlace o hilo",
    "fr": "Pull request : copier le lien ou le fil",
    "ja": "プルリクエスト: リンクまたはスレッドをコピー",
    "ko": "풀 리퀘스트: 링크 또는 스레드 복사",
    "pl": "Pull request: Kopiuj link lub wątek",
    "pt-BR": "Pull request: copiar link ou thread",
    "ru": "Пул-реквест: скопировать ссылку или тред",
    "sv": "Pull request: kopiera länk eller tråd",
    "zh": "PR：复制链接或会话"
}
english = json.loads((source / "en.json").read_text())
for path in sorted(source.glob("*.json")):
    if path.stem == "en":
        continue
    messages = json.loads(path.read_text())
    labels = {}
    for key, message in english.items():
        label = plain(message)
        if label and label not in retained and excluded.search(label):
            continue
        text = plain(messages.get(key))
        if label and text and label != text:
            labels[branded(label)] = branded(text)
    for label, key in settings_ids.items():
        if english.get(key) == label:
            labels[label] = plain(messages.get(key)) or label
    if path.stem in copy_thread_labels:
        labels["Pull Request: Copy Link or Thread"] = copy_thread_labels[path.stem]
    (target / path.name).write_text(
        json.dumps(labels, ensure_ascii=False, sort_keys=True, indent=2) + "\n"
    )
