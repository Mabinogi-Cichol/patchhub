"""Display language selected by the Steam frontend, never by the host OS locale.

Only plugin-owned message literals call t(); source content and user data pass
through unchanged. The language is process-local and is refreshed at startup.
"""

_ui_language = "en"


def normalize_ui_language(value):
    if not isinstance(value, str):
        return "en"
    value = value.strip().lower().replace("_", "-")
    if value == "zh" or value.startswith("zh-") or value in (
        "chinese", "schinese", "tchinese", "sc-schinese", "sc-tchinese"
    ):
        return "zh"
    return "en"


def set_ui_language(value):
    global _ui_language
    _ui_language = normalize_ui_language(value)
    return _ui_language


def get_ui_language():
    return _ui_language


def t(chinese, english, *args):
    message = chinese if _ui_language == "zh" else english
    return message.format(*args) if args else message
