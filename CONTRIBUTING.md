# Como contribuir com o Clodagy

Erros de instalação, incompatibilidades com CLIs, melhorias na documentação em português e problemas de navegação são bons pontos de partida. Você pode escrever em português ou inglês. [Issues](https://github.com/vncs2012/clodagy/issues) · [Pull requests](https://github.com/vncs2012/clodagy/pulls)

Se você está conhecendo o Clodagy, teste a instalação e a primeira tarefa em um projeto de exemplo. Conte se o fluxo funcionou e qual ambiente usou. [Teste de primeira instalação](https://github.com/vncs2012/clodagy/issues/1)

## Relatar um problema

1. Procure um relato existente. Se houver um, acrescente o que muda no seu caso.
2. Informe a versão exibida por `clodagy --help`, o formato de instalação (`.deb`, portátil ou compilado), a distribuição e se a sessão usa X11 ou Wayland. Quando o problema envolver um agente, informe a CLI e a versão dela.
3. Descreva os passos mínimos, o resultado esperado e o observado. Quando ajudar, anexe uma captura ou uma saída curta com dados pessoais, credenciais, links de acesso e código privado removidos.

## Compilar e testar

Use Linux x86-64, Git, Rust via rustup, um linker C e `pkg-config`. A primeira compilação precisa baixar as dependências fixadas no `Cargo.lock`. Para exercitar a interface, use uma sessão gráfica com OpenGL. Os requisitos de empacotamento e a preparação de uma compilação compatível com glibc 2.35 estão no README. [Desenvolvimento e distribuição](README.md#desenvolvimento-e-distribuição)

```sh
git clone https://github.com/vncs2012/clodagy.git
cd clodagy
rustup component add rustfmt clippy
cargo test --locked --release
cargo fmt --all -- --check
cargo clippy --locked --release --all-targets -- -D warnings
```

Para abrir sua compilação em um projeto de exemplo, use `cargo run --locked -- /caminho/do/projeto`. Para mudanças de interface, compile com `cargo build --locked --release` e rode o cenário correspondente. Os testes gráficos descritos no README usam um display separado e CLIs simuladas. [Testes gráficos de navegação](README.md#testes-gráficos-de-navegação) · [Integração de Equipes](README.md#validar-a-integração-de-equipes)

## Enviar uma alteração

- Abra uma issue para discutir alterações grandes ou que afetem compatibilidade. Correções pequenas podem ir direto para um pull request.
- Explique o problema, o comportamento esperado e como verificou a mudança. Para uma alteração de interface, inclua uma captura de um projeto de exemplo quando ela ajudar na revisão.
- Envie código que você tenha o direito de licenciar sob MIT e Apache 2.0, para que quem o receba possa escolher uma delas. Se houver material de terceiros, informe a origem, a licença ou permissão e os avisos exigidos no pull request. [Licença do Clodagy](LICENSE.md)
