import 'dart:convert';
import 'dart:io';

import 'package:flutter/widgets.dart';

import 'generated_strings.dart';

class AppI18n {
  static AppI18n current = AppI18n();

  AppI18n({this.preferencesFile}) {
    final file = preferencesFile;
    if (file == null) return;
    try {
      final data = jsonDecode(file.readAsStringSync());
      if (data is Map && kSupportedLocales.contains(data['locale'])) {
        _preference = data['locale'] as String;
      }
    } on FileSystemException {
      // The preference is optional, including on first launch.
    } on FormatException {
      // An unreadable preference uses the system language.
    }
  }

  final File? preferencesFile;
  String _preference = 'auto';

  String get preference => _preference;

  String get localeCode => preference == 'auto'
      ? normalizeLocaleCode(
          WidgetsBinding.instance.platformDispatcher.locale.toLanguageTag(),
        )
      : preference;

  void setPreference(String preference) {
    if (preference != 'auto' && !kSupportedLocales.contains(preference)) {
      throw ArgumentError.value(preference, 'preference');
    }
    if (preference == _preference) return;
    final file = preferencesFile;
    if (file != null) {
      file.parent.createSync(recursive: true);
      File('${file.path}.tmp')
        ..writeAsStringSync(jsonEncode({'locale': preference}), flush: true)
        ..renameSync(file.path);
    }
    _preference = preference;
  }

  String tr(String key, [Map<String, Object?> params = const {}]) =>
      lookupGeneratedString(
        localeCode,
        key,
        params.isEmpty
            ? null
            : {
                for (final entry in params.entries)
                  if (entry.value case final Object value) entry.key: value,
              },
      );
}

Locale toFlutterLocale(String code) => switch (code) {
  'zh-CN' => const Locale('zh', 'CN'),
  'zh-TW' => const Locale('zh', 'TW'),
  'en' => const Locale('en'),
  'ja' => const Locale('ja'),
  _ => throw ArgumentError.value(code, 'code'),
};

String tr(String key, [Map<String, Object?> params = const {}]) =>
    AppI18n.current.tr(key, params);
