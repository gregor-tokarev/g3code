// File name and extension rules from T3's markdownFileIcon.ts and pierre-icons.ts.
// GPUI paints the SVG alpha mask with the appropriate desktop theme color.
use super::*;

pub(in crate::ui) fn file_icon(path: &Path, size: f32, dark: bool) -> Div {
    specific_file_icon(path, size, dark).unwrap_or_else(|| {
        row().size(px(size)).flex_none().child(
            svg()
                .data(include_bytes!("../../../../assets/files/default.svg").as_slice())
                .size(px(size))
                .flex_none()
                .text_color(rgb(if dark { 0xadadb1 } else { 0x84848a })),
        )
    })
}

pub(in crate::ui) fn specific_file_icon(path: &Path, size: f32, dark: bool) -> Option<Div> {
    named_icon(path, size, dark, None)
}

pub(in crate::ui) fn drag_file_icon(path: &Path, size: f32, dark: bool) -> Div {
    named_icon(
        path,
        size,
        dark,
        Some(if dark { 0xa1a1a1 } else { 0x626262 }),
    )
    .unwrap_or_else(|| file_icon(path, size, dark))
}

fn named_icon(path: &Path, size: f32, dark: bool, color: Option<u32>) -> Option<Div> {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    macro_rules! glyph {
        ($name:literal, $light:literal, $dark:literal) => {
            (
                include_bytes!(concat!("../../../../assets/files/", $name, ".svg")).as_slice(),
                if dark { $dark } else { $light },
            )
        };
    }
    let (bytes, tint) = match name.as_str() {
        "agents.md" => glyph!("agents", 0x84848a, 0xadadb1),
        ".babelrc" | ".babelrc.json" | "babel.config.cjs" | "babel.config.js"
        | "babel.config.json" | "babel.config.mjs" => glyph!("babel", 0xd5a910, 0xffd452),
        ".bash_profile" | ".bashrc" | ".zprofile" | ".zshenv" | ".zshrc" => {
            glyph!("bash", 0x199f43, 0x5ecc71)
        }
        "biome.json" | "biome.jsonc" => glyph!("biome", 0x1a85d4, 0x69b1ff),
        ".browserslistrc" => glyph!("browserslist", 0xd5a910, 0xffd452),
        "bun.lock" | "bun.lockb" | "bunfig.toml" => glyph!("bun", 0x594c5b, 0x79697b),
        "claude.md" => glyph!("claude", 0xd47628, 0xffa359),
        ".dockerignore"
        | "compose.yaml"
        | "compose.yml"
        | "docker-compose.override.yml"
        | "docker-compose.yaml"
        | "docker-compose.yml"
        | "dockerfile" => glyph!("docker", 0x1a85d4, 0x69b1ff),
        "mix.lock" => glyph!("elixir", 0xa631be, 0xd568ea),
        ".eslintignore" | ".eslintrc" | ".eslintrc.cjs" | ".eslintrc.js" | ".eslintrc.json"
        | ".eslintrc.yaml" | ".eslintrc.yml" | "eslint.config.cjs" | "eslint.config.js"
        | "eslint.config.mjs" | "eslint.config.mts" | "eslint.config.ts" => {
            glyph!("eslint", 0x693acf, 0x9d6afb)
        }
        ".gitattributes" | ".gitignore" | ".gitkeep" | ".gitmodules" => {
            glyph!("git", 0xff8c5b, 0xd5512f)
        }
        "readme.md" => glyph!("markdown", 0x199f43, 0x5ecc71),
        "next.config.js" | "next.config.mjs" | "next.config.mts" | "next.config.ts" => {
            glyph!("nextjs", 0x84848a, 0xadadb1)
        }
        "package.json" => glyph!("npm", 0x84848a, 0xadadb1),
        ".oxfmtrc.json" | ".oxfmtrc.jsonc" | ".oxlintrc.json" | ".oxlintrc.jsonc"
        | "oxfmt.config.mts" | "oxfmt.config.ts" | "oxlint.config.mts" | "oxlint.config.ts" => {
            glyph!("oxc", 0x1ca1c7, 0x68cdf2)
        }
        "pnpm-lock.yaml"
        | "pnpm-lock.yml"
        | "pnpm-workspace.yaml"
        | "pnpm-workspace.yml"
        | "pnpmfile.cjs"
        | "pnpmfile.js" => glyph!("pnpm", 0xd47628, 0xffa359),
        ".postcssrc" | ".postcssrc.json" | ".postcssrc.yaml" | ".postcssrc.yml"
        | "postcss.config.cjs" | "postcss.config.js" | "postcss.config.mjs"
        | "postcss.config.ts" => glyph!("postcss", 0xd52c36, 0xff6762),
        ".prettierignore"
        | ".prettierrc"
        | ".prettierrc.cjs"
        | ".prettierrc.js"
        | ".prettierrc.json"
        | ".prettierrc.mjs"
        | ".prettierrc.toml"
        | ".prettierrc.yaml"
        | ".prettierrc.yml"
        | "prettier.config.cjs"
        | "prettier.config.js"
        | "prettier.config.mjs" => glyph!("prettier", 0x17a5af, 0x64d1db),
        "rolldown.config.cjs"
        | "rolldown.config.cts"
        | "rolldown.config.js"
        | "rolldown.config.mjs"
        | "rolldown.config.mts"
        | "rolldown.config.ts" => glyph!("rolldown", 0xd5512f, 0xff8c5b),
        "gemfile" | "rakefile" => glyph!("ruby", 0xd52c36, 0xff6762),
        ".stylelintignore"
        | ".stylelintrc"
        | ".stylelintrc.cjs"
        | ".stylelintrc.js"
        | ".stylelintrc.json"
        | ".stylelintrc.mjs"
        | ".stylelintrc.yaml"
        | ".stylelintrc.yml"
        | "stylelint.config.cjs"
        | "stylelint.config.js"
        | "stylelint.config.mjs" => glyph!("stylelint", 0x84848a, 0xadadb1),
        "svgo.config.cjs" | "svgo.config.js" | "svgo.config.mjs" | "svgo.config.ts" => {
            glyph!("svgo", 0x199f43, 0x5ecc71)
        }
        "tailwind.config.cjs"
        | "tailwind.config.js"
        | "tailwind.config.mjs"
        | "tailwind.config.ts" => glyph!("tailwind", 0x1ca1c7, 0x68cdf2),
        ".terraform.lock.hcl" => glyph!("terraform", 0x693acf, 0x9d6afb),
        "tsconfig.json" => glyph!("typescript", 0x1a85d4, 0x69b1ff),
        "vite.config.js" | "vite.config.mjs" | "vite.config.mts" | "vite.config.ts" => {
            glyph!("vite", 0xa631be, 0xd568ea)
        }
        "vitest.config.cjs"
        | "vitest.config.cts"
        | "vitest.config.js"
        | "vitest.config.mjs"
        | "vitest.config.mts"
        | "vitest.config.ts"
        | "vitest.workspace.js"
        | "vitest.workspace.mjs"
        | "vitest.workspace.mts"
        | "vitest.workspace.ts" => glyph!("vitest", 0x199f43, 0x5ecc71),
        "webpack.config.babel.js"
        | "webpack.config.cjs"
        | "webpack.config.js"
        | "webpack.config.mjs"
        | "webpack.config.ts" => glyph!("webpack", 0x1a85d4, 0x69b1ff),
        _ if name.starts_with("tsconfig.") && name.ends_with(".json") => {
            glyph!("typescript", 0x1a85d4, 0x69b1ff)
        }
        _ => {
            let mut suffix = name.as_str();
            loop {
                let (_, rest) = suffix.split_once('.')?;
                suffix = rest;
                break match rest {
                    "astro" => glyph!("astro", 0xa631be, 0xd568ea),
                    "bash" | "fish" | "sh" | "zsh" => glyph!("bash", 0x199f43, 0x5ecc71),
                    "c" | "h" => glyph!("c", 0x1a85d4, 0x69b1ff),
                    "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" | "inl" => {
                        glyph!("cpp", 0x1a85d4, 0x69b1ff)
                    }
                    "cs" | "csx" => glyph!("csharp", 0xa631be, 0xd568ea),
                    "css" | "less" | "postcss" => glyph!("css", 0x693acf, 0x9d6afb),
                    "dart" => glyph!("dart", 0x1a85d4, 0x69b1ff),
                    "db" | "sql" | "sqlite" | "sqlite3" => glyph!("database", 0xa631be, 0xd568ea),
                    "diff" | "patch" => glyph!("diff", 0x199f43, 0x5ecc71),
                    "ex" | "exs" => glyph!("elixir", 0xa631be, 0xd568ea),
                    "epub" => glyph!("epub", 0x693acf, 0x9d6afb),
                    "eot" | "woff" | "woff2" => glyph!("font", 0x84848a, 0xadadb1),
                    "go" => glyph!("go", 0x1ca1c7, 0x68cdf2),
                    "gql" | "graphql" => glyph!("graphql", 0xd32a61, 0xff678d),
                    "hs" | "lhs" => glyph!("haskell", 0x693acf, 0x9d6afb),
                    "htm" | "html" => glyph!("html", 0xd47628, 0xffa359),
                    "avif" | "bmp" | "gif" | "heic" | "heif" | "icns" | "ico" | "jpeg" | "jpg"
                    | "png" | "webp" => glyph!("image", 0xd32a61, 0xff678d),
                    "java" => glyph!("java", 0xd47628, 0xffa359),
                    "cjs" | "js" | "mjs" => glyph!("javascript", 0xd5a910, 0xffd452),
                    "spec.js" | "spec.jsx" | "test.js" | "test.jsx" => {
                        glyph!("javascript_test", 0xd52c36, 0xff6762)
                    }
                    "json" | "jsonc" => glyph!("json", 0xd47628, 0xffa359),
                    "kt" | "kts" => glyph!("kotlin", 0xd32a61, 0xff678d),
                    "lua" | "luau" => glyph!("lua", 0x1a85d4, 0x69b1ff),
                    "md" | "mdx" | "mdx.tsx" => glyph!("markdown", 0x199f43, 0x5ecc71),
                    "m" | "mm" => glyph!("objc", 0xd5512f, 0xff8c5b),
                    "pdf" => glyph!("pdf", 0xd52c36, 0xff6762),
                    "php" => glyph!("php", 0x693acf, 0x9d6afb),
                    "ps1" | "psd1" | "psm1" => glyph!("powershell", 0x1a85d4, 0x69b1ff),
                    "py" | "pyi" | "pyw" | "pyx" => glyph!("python", 0x1a85d4, 0x69b1ff),
                    "r" => glyph!("r", 0x1a85d4, 0x69b1ff),
                    "jsx" | "tsx" => glyph!("react", 0x1ca1c7, 0x68cdf2),
                    "erb" | "rake" | "rb" => glyph!("ruby", 0xd52c36, 0xff6762),
                    "rs" => glyph!("rust", 0xd47628, 0xffa359),
                    "sass" | "scss" => glyph!("sass", 0xd32a61, 0xff678d),
                    "scala" => glyph!("scala", 0xd52c36, 0xff6762),
                    "odp" | "ppt" | "pptx" => glyph!("slides", 0xd47628, 0xffa359),
                    "csv" | "ods" | "tsv" | "xls" | "xlsx" => {
                        glyph!("spreadsheet", 0x199f43, 0x5ecc71)
                    }
                    "svelte" => glyph!("svelte", 0xd52c36, 0xff6762),
                    "svg" => glyph!("svg", 0xd47628, 0xffa359),
                    "swift" => glyph!("swift", 0xd47628, 0xffa359),
                    "tf" | "tfstate" | "tfvars" => glyph!("terraform", 0x693acf, 0x9d6afb),
                    "env" | "env.development" | "env.local" | "env.production" | "ini" | "txt" => {
                        glyph!("text", 0x84848a, 0xadadb1)
                    }
                    "toml" => glyph!("toml", 0x84848a, 0xadadb1),
                    "cts" | "mts" | "ts" => glyph!("typescript", 0x1a85d4, 0x69b1ff),
                    "spec.ts" | "spec.tsx" | "test.ts" | "test.tsx" => {
                        glyph!("typescript_test", 0xd52c36, 0xff6762)
                    }
                    "avi" | "m4v" | "mkv" | "mov" | "mp4" | "ogv" | "webm" => {
                        glyph!("video", 0xa631be, 0xd568ea)
                    }
                    "code-workspace" => glyph!("vscode", 0x1a85d4, 0x69b1ff),
                    "vue" => glyph!("vue", 0x199f43, 0x5ecc71),
                    "wasm" => glyph!("wasm", 0x693acf, 0x9d6afb),
                    "doc" | "docx" | "odt" | "rtf" => glyph!("word", 0x1a85d4, 0x69b1ff),
                    "xml" | "xsd" | "xsl" | "xslt" => glyph!("xml", 0xd47628, 0xffa359),
                    "yaml" | "yml" => glyph!("yml", 0xd52c36, 0xff6762),
                    "zig" => glyph!("zig", 0xd47628, 0xffa359),
                    "7z" | "bz2" | "gz" | "jar" | "rar" | "tar" | "tgz" | "zip" => {
                        glyph!("zip", 0xd47628, 0xffa359)
                    }
                    _ => continue,
                };
            }
        }
    };
    Some(
        row().size(px(size)).flex_none().child(
            svg()
                .data(bytes)
                .size(px(size))
                .flex_none()
                .text_color(rgb(color.unwrap_or(tint))),
        ),
    )
}
