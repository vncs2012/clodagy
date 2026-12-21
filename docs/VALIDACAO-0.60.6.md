# Clodagy 0.60.6

O código próprio passa a ter a opção de licença MIT ou Apache 2.0. As CLIs aparecem por nome e iniciais no aplicativo. Os pacotes portáteis e Debian incluem as licenças, os avisos de terceiros e um guia de instalação. Os guias anteriores seguem disponíveis no repositório. [Licença](https://github.com/vncs2012/clodagy/blob/main/LICENSE.md) · [Documentação](https://github.com/vncs2012/clodagy#clodagy)

## Validação local em 21 de dezembro de 2026

- A compilação Linux x86-64 foi vinculada com as bibliotecas do Ubuntu 22.04. O maior símbolo da glibc requerido pelo Clodagy é `GLIBC_2.35`.
- A formatação passou e a suíte Rust em modo release teve 579 testes aprovados e 3 ignorados, com execução em série.
- Em Xvfb, com CLIs simuladas e perfis temporários, passaram a troca de projetos, a busca, a lista de pendências, a decisão única e a preservação do rascunho nos temas claro e escuro.
- Em Weston 14.0.2, o Clodagy abriu uma janela Wayland e enviou quadros ao compositor com renderização por software. Esse ensaio cobre a abertura da janela.

Se você usa o Clodagy no Linux, compartilhe o resultado da primeira instalação e os detalhes do ambiente. [Teste de primeira instalação](https://github.com/vncs2012/clodagy/issues/1)
