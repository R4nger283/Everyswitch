/// A text in the user's language. The key is the English text; `{0}`, `{1}` are filled in.
#[macro_export]
macro_rules! t {
    ($key:literal) => {
        $crate::lang::lookup($key).to_owned()
    };
    ($key:literal, $($value:expr),+ $(,)?) => {
        $crate::lang::fill($crate::lang::lookup($key), &[$(&$value as &dyn ::std::fmt::Display),+])
    };
}
