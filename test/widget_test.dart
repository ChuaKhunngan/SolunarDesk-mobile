import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:solunardesk_mobile/main.dart';

void main() {
  testWidgets('SolunarDesk home screen renders localized chrome',
      (WidgetTester tester) async {
    await tester.pumpWidget(const ProviderScope(child: SolunarDeskApp()));
    expect(find.text('SolunarDesk'), findsOneWidget);
    expect(find.text('远程控制'), findsOneWidget);
  });
}
