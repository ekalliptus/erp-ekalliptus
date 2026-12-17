class AppConfig {
  static const String apiBaseUrl = String.fromEnvironment(
    'API_BASE_URL',
    defaultValue: 'https://erp-api.ekalliptus.com',
  );

  static const String supabaseUrl = String.fromEnvironment(
    'SUPABASE_URL',
    defaultValue: 'https://supabase.ekalliptus.com',
  );

  static const String supabaseAnonKey = String.fromEnvironment(
    'SUPABASE_ANON_KEY',
    defaultValue: '',
  );

  static const String authOrigin = String.fromEnvironment(
    'AUTH_ORIGIN',
    defaultValue: 'https://my.ekalliptus.com',
  );

  static const String supportEmail = 'alul@ekalliptus.com';
  static const String appVersion = '1.3.12';
  static const int appBuildNumber = 16;
  static const String defaultUpdateUrl = 'https://my.ekalliptus.com';
}
