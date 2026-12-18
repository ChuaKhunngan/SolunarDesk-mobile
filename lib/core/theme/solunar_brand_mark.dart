import 'package:flutter/material.dart';

/// Vector brand emblem matching SolunarDesk desktop (crescent moon + solar star glow).
class SolunarBrandMark extends StatelessWidget {
  const SolunarBrandMark({super.key, this.size = 28});

  final double size;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: size,
      height: size,
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        gradient: const LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [Color(0xFF7B6BFF), Color(0xFF4B3FD6)],
        ),
        boxShadow: [
          BoxShadow(
            color: const Color(0xFF6E6BFF).withValues(alpha: 0.42),
            blurRadius: 12,
            offset: const Offset(0, 3),
          ),
        ],
      ),
      child: CustomPaint(
        painter: _SolunarGlyphPainter(),
      ),
    );
  }
}

class _SolunarGlyphPainter extends CustomPainter {
  @override
  void paint(Canvas canvas, Size size) {
    final cx = size.width * 0.5;
    final cy = size.height * 0.5;
    final r = size.width * 0.30;

    final moonPath = Path()
      ..addOval(Rect.fromCircle(center: Offset(cx, cy), radius: r));
    final cutoutPath = Path()
      ..addOval(
        Rect.fromCircle(
          center: Offset(cx + r * 0.42, cy - r * 0.30),
          radius: r * 0.84,
        ),
      );
    final crescent = Path.combine(PathOperation.difference, moonPath, cutoutPath);

    canvas.drawPath(
      crescent,
      Paint()
        ..color = Colors.white
        ..style = PaintingStyle.fill
        ..isAntiAlias = true,
    );

    // Solar spark dot
    canvas.drawCircle(
      Offset(cx + r * 0.58, cy - r * 0.45),
      size.width * 0.085,
      Paint()
        ..color = const Color(0xFFFFD685)
        ..isAntiAlias = true,
    );
  }

  @override
  bool shouldRepaint(covariant CustomPainter oldDelegate) => false;
}
