import 'dart:typed_data';
import 'package:dio/dio.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import '../config/app_config.dart';

class AuthException implements Exception {
  final String message;
  const AuthException(this.message);

  @override
  String toString() => message;
}

class AuthSessionSnapshot {
  final String jwt;
  final String email;
  const AuthSessionSnapshot({required this.jwt, required this.email});
}

class AuthService {
  static const _keyJwt = 'ekalliptus_jwt';
  static const _keyRefresh = 'ekalliptus_refresh_token';
  static const _keyEmail = 'ekalliptus_auth_email';

  final FlutterSecureStorage _storage;
  final Dio _dio;

  AuthService({FlutterSecureStorage? storage, Dio? dio})
      : _storage = storage ?? const FlutterSecureStorage(),
        _dio = dio ??
            Dio(
              BaseOptions(
                baseUrl: '${AppConfig.supabaseUrl}/auth/v1',
                connectTimeout: const Duration(seconds: 15),
                receiveTimeout: const Duration(seconds: 20),
                headers: {
                  'Origin': AppConfig.authOrigin,
                  'Content-Type': 'application/json',
                  if (AppConfig.supabaseAnonKey.isNotEmpty) 'apikey': AppConfig.supabaseAnonKey,
                },
                validateStatus: (s) => s != null && s < 500,
              ),
            );

  Future<AuthSessionSnapshot?> restoreSession() async {
    final jwt = await _storage.read(key: _keyJwt);
    final email = await _storage.read(key: _keyEmail);
    if (jwt != null && jwt.isNotEmpty && email != null && email.isNotEmpty) {
      return AuthSessionSnapshot(jwt: jwt, email: email);
    }
    return null;
  }

  Future<String?> readStoredJwt() => _storage.read(key: _keyJwt);

  Future<String?> refreshJwt() async {
    final refreshToken = await _storage.read(key: _keyRefresh);
    if (refreshToken == null || refreshToken.isEmpty) return null;

    final res = await _dio.post<Map<String, dynamic>>(
      '/token?grant_type=refresh_token',
      data: {'refresh_token': refreshToken},
    );
    if (res.statusCode == 200 && res.data?['access_token'] is String) {
      final jwt = res.data!['access_token'] as String;
      await _storage.write(key: _keyJwt, value: jwt);
      if (res.data?['refresh_token'] is String) {
        await _storage.write(
          key: _keyRefresh,
          value: res.data!['refresh_token'] as String,
        );
      }
      return jwt;
    }
    return null;
  }

  Future<AuthSessionSnapshot> signInEmail({
    required String email,
    required String password,
  }) async {
    final normalizedEmail = email.trim().toLowerCase();
    final res = await _dio.post<Map<String, dynamic>>(
      '/token?grant_type=password',
      data: {
        'email': normalizedEmail,
        'password': password,
      },
    );
    if ((res.statusCode ?? 500) >= 400) {
      final errMsg = res.data?['error_description']?.toString() ??
          res.data?['msg']?.toString() ??
          res.data?['message']?.toString() ??
          res.data?['error']?.toString() ??
          'Autentikasi gagal (HTTP ${res.statusCode}).';
      throw AuthException(errMsg);
    }

    final jwt = res.data?['access_token']?.toString();
    final refresh = res.data?['refresh_token']?.toString();
    if (jwt == null || jwt.isEmpty) {
      throw const AuthException('Sesi terbentuk tetapi token JWT tidak diterima dari layanan auth.');
    }

    await _storage.write(key: _keyJwt, value: jwt);
    await _storage.write(key: _keyEmail, value: normalizedEmail);
    if (refresh != null && refresh.isNotEmpty) {
      await _storage.write(key: _keyRefresh, value: refresh);
    }

    return AuthSessionSnapshot(jwt: jwt, email: normalizedEmail);
  }

  Future<AuthSessionSnapshot> signUpEmail({
    required String name,
    required String email,
    required String password,
  }) async {
    final normalizedEmail = email.trim().toLowerCase();
    final res = await _dio.post<Map<String, dynamic>>(
      '/signup',
      data: {
        'email': normalizedEmail,
        'password': password,
        'data': {'full_name': name.trim()},
      },
    );
    if ((res.statusCode ?? 500) >= 400) {
      final errMsg = res.data?['error_description']?.toString() ??
          res.data?['msg']?.toString() ??
          res.data?['message']?.toString() ??
          res.data?['error']?.toString() ??
          'Pendaftaran gagal (HTTP ${res.statusCode}).';
      throw AuthException(errMsg);
    }

    final jwt = res.data?['access_token']?.toString();
    final refresh = res.data?['refresh_token']?.toString();
    if (jwt == null || jwt.isEmpty) {
      throw const AuthException('Pendaftaran membutuhkan konfirmasi email atau kode aktivasi.');
    }

    await _storage.write(key: _keyJwt, value: jwt);
    await _storage.write(key: _keyEmail, value: normalizedEmail);
    if (refresh != null && refresh.isNotEmpty) {
      await _storage.write(key: _keyRefresh, value: refresh);
    }

    return AuthSessionSnapshot(jwt: jwt, email: normalizedEmail);
  }

  Future<void> signOut() async {
    try {
      final jwt = await _storage.read(key: _keyJwt);
      if (jwt != null && jwt.isNotEmpty) {
        await _dio.post<dynamic>(
          '/logout',
          data: const {},
          options: Options(headers: {'Authorization': 'Bearer $jwt'}),
        );
      }
    } catch (_) {
      // Best-effort remote signout; always clear local credentials.
    } finally {
      await _storage.delete(key: _keyJwt);
      await _storage.delete(key: _keyRefresh);
      await _storage.delete(key: _keyEmail);
    }
  }
}

Future<void> uploadBytesToPresignedUrl({
  required String uploadUrl,
  required Uint8List bytes,
  required String contentType,
}) async {
  final dio = Dio();
  await dio.put<void>(
    uploadUrl,
    data: Stream.fromIterable([bytes]),
    options: Options(
      headers: {
        'Content-Type': contentType,
        Headers.contentLengthHeader: bytes.length,
      },
    ),
  );
}
