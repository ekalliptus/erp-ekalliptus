use laravel::db;
use laravel::str::Uuid;
use laravel::time::Timestamp;

/// A row of `employees`: one person who works for the company, whether or not they have a login.
#[derive(Clone, Debug, db::FromRow)]
pub struct Employee {
    pub id: Uuid,
    pub auth_user_id: Option<String>,
    pub role_id: Uuid,
    pub employee_code: String,
    pub full_name: String,
    pub email: String,
    pub username: Option<String>,
    pub claim_code_hash: Option<String>,
    pub phone: Option<String>,
    pub base_salary: i64,
    pub is_active: bool,
    pub avatar_object_key: Option<String>,
    #[db(json)]
    pub face_descriptors: Option<serde_json::Value>,
    pub face_reference_selfie_key: Option<String>,
    pub face_enrolled_at: Option<Timestamp>,
    pub created_at: Timestamp,
}

impl Employee {
    /// The whole row as the Node.js service returns it, with rupiah as a string.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id,
            "auth_user_id": self.auth_user_id,
            "role_id": self.role_id,
            "employee_code": self.employee_code,
            "full_name": self.full_name,
            "email": self.email,
            "username": self.username,
            "claim_code_hash": self.claim_code_hash,
            "phone": self.phone,
            "base_salary": self.base_salary.to_string(),
            "is_active": self.is_active,
            "avatar_object_key": self.avatar_object_key,
            "face_descriptors": self.face_descriptors,
            "face_reference_selfie_key": self.face_reference_selfie_key,
            "face_enrolled_at": self.face_enrolled_at.map(|at| format!("{at:.3}")),
            "created_at": format!("{:.3}", self.created_at),
        })
    }
}
