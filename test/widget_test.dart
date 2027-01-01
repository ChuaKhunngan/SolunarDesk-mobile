import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:solunardesk_mobile/core/l10n/app_strings.dart';
import 'package:solunardesk_mobile/core/models/viewer_models.dart';
import 'package:solunardesk_mobile/main.dart';

void main() {
  testWidgets('SolunarDesk home screen renders localized chrome',
      (WidgetTester tester) async {
    await tester.pumpWidget(const ProviderScope(child: SolunarDeskApp()));
    expect(find.text('远程控制'), findsOneWidget);
    expect(find.text('最近连接'), findsOneWidget);
    expect(find.text('收藏设备'), findsOneWidget);
  });

  test('SessionOrientationMode cycles cleanly from portrait back to auto', () {
    final step1 = SessionOrientationMode.cycleNext(
      currentMode: SessionOrientationMode.auto,
      currentOrientation: Orientation.portrait,
      cycleOrigin: null,
    );
    expect(step1.$1, SessionOrientationMode.landscape);
    expect(step1.$2, Orientation.portrait);

    final step2 = SessionOrientationMode.cycleNext(
      currentMode: step1.$1,
      currentOrientation: Orientation.landscape,
      cycleOrigin: step1.$2,
    );
    expect(step2.$1, SessionOrientationMode.portrait);
    expect(step2.$2, Orientation.portrait);

    final step3 = SessionOrientationMode.cycleNext(
      currentMode: step2.$1,
      currentOrientation: Orientation.portrait,
      cycleOrigin: step2.$2,
    );
    expect(step3.$1, SessionOrientationMode.auto);
    expect(step3.$2, isNull);
  });

  test('SessionOrientationMode cycles cleanly from landscape back to auto', () {
    final step1 = SessionOrientationMode.cycleNext(
      currentMode: SessionOrientationMode.auto,
      currentOrientation: Orientation.landscape,
      cycleOrigin: null,
    );
    expect(step1.$1, SessionOrientationMode.portrait);
    expect(step1.$2, Orientation.landscape);

    final step2 = SessionOrientationMode.cycleNext(
      currentMode: step1.$1,
      currentOrientation: Orientation.portrait,
      cycleOrigin: step1.$2,
    );
    expect(step2.$1, SessionOrientationMode.landscape);
    expect(step2.$2, Orientation.landscape);

    final step3 = SessionOrientationMode.cycleNext(
      currentMode: step2.$1,
      currentOrientation: Orientation.landscape,
      cycleOrigin: step2.$2,
    );
    expect(step3.$1, SessionOrientationMode.auto);
    expect(step3.$2, isNull);
  });

  test('SessionOrientationMode recovers to auto if cycleOrigin is missing', () {
    final fromLandscape = SessionOrientationMode.cycleNext(
      currentMode: SessionOrientationMode.landscape,
      currentOrientation: Orientation.landscape,
      cycleOrigin: null,
    );
    expect(fromLandscape.$1, SessionOrientationMode.auto);
    expect(fromLandscape.$2, isNull);

    final fromPortrait = SessionOrientationMode.cycleNext(
      currentMode: SessionOrientationMode.portrait,
      currentOrientation: Orientation.portrait,
      cycleOrigin: null,
    );
    expect(fromPortrait.$1, SessionOrientationMode.auto);
    expect(fromPortrait.$2, isNull);
  });

  test('All languages define orientation mode and toast labels', () {
    for (final lang in AppLanguage.values) {
      final strings = AppStrings(lang);
      for (final mode in SessionOrientationMode.values) {
        expect(strings.t(mode.l10nKey), isNot(mode.l10nKey));
        expect(strings.t(mode.toastKey), isNot(mode.toastKey));
      }
    }
  });
}
