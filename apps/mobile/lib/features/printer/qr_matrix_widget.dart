import 'dart:convert';
import 'package:flutter/material.dart';
import 'package:qr/qr.dart';

/// Renders an OpenWA QR payload either from a raw QR string via `package:qr`
/// or a `data:image/...;base64,...` data URI.
class QrMatrixWidget extends StatelessWidget {
  final String data;
  final double size;

  const QrMatrixWidget({
    super.key,
    required this.data,
    this.size = 216,
  });

  @override
  Widget build(BuildContext context) {
    final trimmed = data.trim();
    if (trimmed.isEmpty) {
      return const SizedBox.shrink();
    }
    if (trimmed.startsWith('data:image/')) {
      final commaIdx = trimmed.indexOf(',');
      if (commaIdx > 0) {
        try {
          final bytes = base64Decode(trimmed.substring(commaIdx + 1));
          return Container(
            width: size,
            height: size,
            padding: const EdgeInsets.all(8),
            decoration: BoxDecoration(
              color: Colors.white,
              borderRadius: BorderRadius.circular(12),
            ),
            child: Image.memory(bytes, fit: BoxFit.contain),
          );
        } catch (_) {
          // Fall back to QR matrix painter when data URI decoding fails.
        }
      }
    }

    try {
      final qrCode = QrCode.fromData(
        data: trimmed,
        errorCorrectLevel: QrErrorCorrectLevel.M,
      );
      final qrImage = QrImage(qrCode);
      return Container(
        width: size,
        height: size,
        padding: const EdgeInsets.all(12),
        decoration: BoxDecoration(
          color: Colors.white,
          borderRadius: BorderRadius.circular(12),
          border: Border.all(color: const Color(0xFFE2E8F0)),
        ),
        child: CustomPaint(
          painter: _QrMatrixPainter(qrImage),
          size: Size.square(size - 24),
        ),
      );
    } catch (_) {
      return Container(
        width: size,
        padding: const EdgeInsets.all(12),
        decoration: BoxDecoration(
          color: Colors.white,
          borderRadius: BorderRadius.circular(12),
          border: Border.all(color: const Color(0xFFE2E8F0)),
        ),
        child: Text(
          trimmed,
          style: const TextStyle(fontSize: 11, color: Colors.black87),
        ),
      );
    }
  }
}

class _QrMatrixPainter extends CustomPainter {
  final QrImage image;

  const _QrMatrixPainter(this.image);

  @override
  void paint(Canvas canvas, Size size) {
    final count = image.moduleCount;
    if (count <= 0) return;
    final moduleSize = size.width / count;
    // Hard edges: smoothed modules leave faint seams that a scanner can misread.
    final paint = Paint()
      ..color = const Color(0xFF0F172A)
      ..style = PaintingStyle.fill
      ..isAntiAlias = false;

    for (var row = 0; row < count; row++) {
      for (var col = 0; col < count; col++) {
        if (image.isDark(row, col)) {
          canvas.drawRect(
            Rect.fromLTWH(
              col * moduleSize,
              row * moduleSize,
              moduleSize + 0.15,
              moduleSize + 0.15,
            ),
            paint,
          );
        }
      }
    }
  }

  @override
  bool shouldRepaint(covariant _QrMatrixPainter oldDelegate) =>
      oldDelegate.image != image;
}
