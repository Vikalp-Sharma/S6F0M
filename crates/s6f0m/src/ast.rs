//! Abstract syntax tree for S6F0M.

#[derive(Clone, Copy, Debug, Default)]
pub struct Sp {
    pub line: u32,
    pub col: u32,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub sp: Sp,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Num(f32),
    Str(String),
    Var(String),
    Call { name: String, args: Vec<Expr> },
    Unary { op: UnOp, expr: Box<Expr> },
    Binary { op: BinOp, left: Box<Expr>, right: Box<Expr> },
    List(Vec<Expr>),
    Index { base: Box<Expr>, index: Box<Expr> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
    BitNot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Set,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub sp: Sp,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Hold { name: String, init: Option<Expr> },
    Assign { name: String, op: AssignOp, value: Expr },
    Expr(Expr),
    When {
        cond: Expr,
        then_body: Vec<Stmt>,
        elifs: Vec<(Expr, Vec<Stmt>, Sp)>,
        else_body: Option<Vec<Stmt>>,
    },
    Ring { count: Expr, var: Option<String>, body: Vec<Stmt> },
    During { cond: Expr, body: Vec<Stmt> },
    Halt,
    Skip,
    Give(Option<Expr>),
}

#[derive(Clone, Debug)]
pub enum Item {
    Use(String, Sp),
    Fog { name: String, items: Vec<Item>, sp: Sp },
    Global { name: String, init: Option<Expr>, sp: Sp },
    Craft { name: String, params: Vec<String>, body: Vec<Stmt>, sp: Sp },
    State { body: Vec<Stmt>, sp: Sp },
    Pool { body: Vec<Stmt>, sp: Sp },
}

#[derive(Clone, Debug, Default)]
pub struct Program {
    pub items: Vec<Item>,
}

impl Expr {
    pub fn new(kind: ExprKind, sp: Sp) -> Self {
        Expr { kind, sp }
    }
}

impl Stmt {
    pub fn new(kind: StmtKind, sp: Sp) -> Self {
        Stmt { kind, sp }
    }
}
