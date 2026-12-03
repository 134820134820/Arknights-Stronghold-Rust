use serde_json::{Number, Value};

pub(crate) trait Output {
    fn array(&mut self, len: usize, entries: impl FnOnce(&mut Self));
    fn number(&mut self, value: Number);
    fn boolean(&mut self, value: bool);
    fn string(&mut self, value: &str);
    fn null(&mut self);
    fn json(&mut self, value: &Value);
    fn field(&mut self, value: impl Field)
    where
        Self: Sized,
    {
        value.write(self);
    }
}

pub(crate) trait Field {
    fn write(self, out: &mut impl Output);
}

macro_rules! integer {
    ($($kind:ty),*) => {$(
        impl Field for $kind {
            fn write(self, out: &mut impl Output) {
                out.number(Number::from(self));
            }
        }
    )*};
}
integer!(i32, i64, u32, u64, usize);

impl Field for f64 {
    fn write(self, out: &mut impl Output) {
        if let Some(number) = Number::from_f64(self) {
            out.number(number);
        } else {
            out.null();
        }
    }
}
impl Field for bool {
    fn write(self, out: &mut impl Output) {
        out.boolean(self);
    }
}
impl Field for &str {
    fn write(self, out: &mut impl Output) {
        out.string(self);
    }
}
impl Field for &Value {
    fn write(self, out: &mut impl Output) {
        out.json(self);
    }
}
impl<T: Field> Field for Option<T> {
    fn write(self, out: &mut impl Output) {
        match self {
            Some(value) => value.write(out),
            None => out.null(),
        }
    }
}
pub(crate) struct Seq<I>(pub(crate) I);
impl<I: ExactSizeIterator<Item: Field>> Field for Seq<I> {
    fn write(self, out: &mut impl Output) {
        out.array(self.0.len(), |out| {
            for value in self.0 {
                value.write(out);
            }
        });
    }
}

pub(crate) struct Finite(pub(crate) f64);
impl Field for Finite {
    fn write(self, out: &mut impl Output) {
        if self.0.is_finite() {
            self.0.write(out);
        } else {
            out.string(if self.0 > 0. {
                "+inf"
            } else if self.0 < 0. {
                "-inf"
            } else {
                "nan"
            });
        }
    }
}

macro_rules! row {
    ($out:expr; $($field:expr),+ $(,)?) => {
        $out.array([$(stringify!($field)),+].len(), |out| {
            $(out.field($field);)+
        });
    };
}
pub(crate) use row;

macro_rules! tuple {
    ($( $t:ident : $field:ident ),+) => {
        impl<$($t: Field),+> Field for ($($t),+,) {
            fn write(self, out: &mut impl Output) {
                let ($($field),+,) = self;
                row!(out; $($field),+);
            }
        }
    };
}
tuple!(A:a,B:b,C:c);
tuple!(A:a,B:b,C:c,D:d);
tuple!(A:a,B:b,C:c,D:d,E:e);
tuple!(A:a,B:b,C:c,D:d,E:e,F:f,G:g,H:h,I:i,J:j);

pub(crate) struct Json(pub(crate) Vec<Value>);
impl Output for Json {
    fn array(&mut self, len: usize, entries: impl FnOnce(&mut Self)) {
        let mut row = Self(Vec::with_capacity(len));
        entries(&mut row);
        self.0.push(Value::Array(row.0));
    }
    fn number(&mut self, value: Number) {
        self.0.push(Value::Number(value));
    }
    fn boolean(&mut self, value: bool) {
        self.0.push(Value::Bool(value));
    }
    fn string(&mut self, value: &str) {
        self.0.push(Value::String(value.into()));
    }
    fn null(&mut self) {
        self.0.push(Value::Null);
    }
    fn json(&mut self, value: &Value) {
        self.0.push(value.clone());
    }
}
