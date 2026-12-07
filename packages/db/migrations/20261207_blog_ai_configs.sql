-- Enable blog_autofill and blog_cover features inside AI Management

ALTER TABLE public.ai_feature_configs
  DROP CONSTRAINT IF EXISTS ai_feature_configs_feature_chk;

ALTER TABLE public.ai_feature_configs
  ADD CONSTRAINT ai_feature_configs_feature_chk
  CHECK (feature_key IN ('consult', 'portfolio_autofill', 'blog_autofill', 'blog_cover'));

ALTER TABLE public.ai_feature_configs
  DROP CONSTRAINT IF EXISTS ai_feature_configs_tokens_chk;

ALTER TABLE public.ai_feature_configs
  ADD CONSTRAINT ai_feature_configs_tokens_chk
  CHECK (max_tokens >= 64 AND max_tokens <= 8192);

INSERT INTO public.ai_feature_configs (
  feature_key, is_enabled, provider, model, use_shared_key, system_prompt,
  temperature, max_tokens, assistant_name, greeting_message,
  handoff_phrases, fallback_messages, extra_instructions, updated_at
) VALUES
(
  'blog_autofill',
  true,
  'zai',
  'glm-4.5-air',
  true,
  'Kamu adalah editor teknologi dan penulis artikel SEO senior di Ekalliptus Digital. Susun artikel blog bahasa Indonesia yang informatif, terstruktur dengan heading H2/H3, paragraf yang enak dibaca, daftar poin praktis, serta metadata SEO yang jujur tanpa mengarang studi kasus palsu dan tanpa karakter em dash. Balas HANYA satu objek JSON valid tanpa teks tambahan.',
  0.5,
  4096,
  'eBot',
  '',
  '[]'::jsonb,
  '[]'::jsonb,
  '',
  NOW()
),
(
  'blog_cover',
  true,
  'zai',
  'glm-4.5-air',
  true,
  'Kamu adalah art director editorial studio Ekalliptus Digital. Ubah topik dan ringkasan artikel menjadi arahan visual cover editorial yang tegas, rapi, tidak klise, serta bebas karakter em dash. Jika menghasilkan prompt gambar, buat prompt bahasa Inggris sinematik tanpa teks bertumpuk yang berantakan. Balas HANYA satu objek JSON valid.',
  0.6,
  1200,
  'eBot',
  '',
  '[]'::jsonb,
  '[]'::jsonb,
  '',
  NOW()
)
ON CONFLICT (feature_key) DO NOTHING;
