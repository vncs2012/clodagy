# Avisos de terceiros

As licenças e permissões desta página pertencem aos respectivos titulares. O alcance da licença dupla do código próprio está em [Licença do Clodagy](LICENSE.md).

| Material | Origem e termos |
| --- | --- |
| **ai-memory 3.7.8** | Copyright (c) 2026 Fabio Akita, licença MIT. O Clodagy o executa como processo separado. O texto original acompanha o `.tar.gz` em `lib/clodagy/ai-memory.LICENSE` e o `.deb` em `/usr/share/doc/clodagy/ai-memory.LICENSE`. As [atribuições das dependências](licenses/third-party/ai-memory-3.7.8/RUST-DEPENDENCIES.txt) incluem a MPL 2.0 do `option-ext` 0.2.0. Os [avisos do runtime Rust 1.95](licenses/third-party/ai-memory-3.7.8/rust-1.95) seguem na mesma pasta. [Release e código-fonte do ai-memory](https://github.com/akitaonrails/ai-memory/releases/tag/v3.7.8) · [Código-fonte do option-ext 0.2.0 sob MPL 2.0](https://crates.io/api/v1/crates/option-ext/0.2.0/download) |
| **Fontes da interface** | Adwaita Sans e Fira Code em subconjuntos incorporados ao desktop. Os avisos e os termos SIL Open Font License 1.1 acompanham [Adwaita](licenses/third-party/trilha/Adwaita-LICENCA.txt) e [Fira Code](licenses/third-party/trilha/FiraCode-LICENCA.txt). |
| **Fontes de egui/epaint 0.31.1** | A opção `default_fonts` incorpora Hack, Noto Emoji, Ubuntu Light e emoji-icon-font. Os textos de origem estão em [licenses/third-party/epaint_default_fonts-0.31.1](licenses/third-party/epaint_default_fonts-0.31.1). [Fontes e licenças no egui](https://github.com/emilk/egui/tree/0.31.1/crates/epaint_default_fonts/fonts) |
| **syntect 5.3.0** | O binário incorpora as sintaxes e temas padrão. O texto MIT do crate e as licenças das revisões fixadas de Sublime Packages, Rust/Sublime, InspiredGitHub, Solarized e Spacegray estão em [licenses/third-party/syntect-5.3.0](licenses/third-party/syntect-5.3.0). [Origens dos dados](https://github.com/trishume/syntect/blob/e4670846ecf16d8832db6c43d531bec466214e27/.gitmodules) |
| **Dependências Rust** | O [inventário por versão](licenses/third-party/RUST-DEPENDENCIES.txt) reúne os avisos das dependências de runtime selecionadas para `x86_64-unknown-linux-gnu`. O [runtime Rust 1.93.1](licenses/third-party/rust-1.93.1) tem os textos do projeto Rust e a atribuição da compilação Ubuntu. |
| **Marcas das CLIs** | Claude Code, Codex, Antigravity e OpenCode identificam ferramentas de seus titulares. A interface usa iniciais desenhadas pelo Clodagy. O [inventário histórico](assets/agentes/README.md) registra a origem dos ícones que ainda podem aparecer nas capturas antigas do repositório. |
| **Fontes no guia PDF** | O PDF contém subconjuntos incorporados de Lato e Liberation Mono. Registre a versão exata da fonte ao regenerar o guia. [Lato](https://github.com/latofonts/lato-source) · [Liberation Fonts](https://github.com/liberationfonts/liberation-fonts) |

As bibliotecas de sistema declaradas pelo `.deb` são instaladas à parte pelo gerenciador de pacotes. As capturas históricas e o PDF permanecem junto à documentação no repositório. Os pacotes incluem o guia de instalação da versão e seu relatório.

## Atualizar as atribuições Rust

Use [cargo-about 0.9.3](https://github.com/EmbarkStudios/cargo-about/releases/tag/0.9.3) e regenere o arquivo se o manifesto ou o lockfile mudar. Confira o inventário e os avisos adicionais de fontes, dados incorporados e do executável ai-memory sempre que suas versões mudarem. A geração lê os textos dos crates disponíveis localmente e pode recorrer ao texto padrão da licença quando o crate não traz uma cópia. Para esses casos, confira avisos específicos na origem antes de publicar.

```sh
cargo about generate --locked --fail --format json > /tmp/clodagy-about.json
python3 scripts/generate-rust-notices.py < /tmp/clodagy-about.json > /tmp/clodagy-rust-notices.txt
cp /tmp/clodagy-rust-notices.txt licenses/third-party/RUST-DEPENDENCIES.txt
```
