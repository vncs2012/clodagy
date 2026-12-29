# Clodagy 0.65.0 — validação local para Linux x86-64

Versão candidata para avaliação. A validação da interface atual e a verificação dos pacotes anteriores à revisão de Equipes ocorreram em etapas distintas.

## Equipes na prévia atual

O Quadro mantém as quatro colunas em notebook e monitor grande. Os testes conferem o arraste manual para **Sua decisão**, a distinção entre bloqueio e revisão, a seleção de pedidos e a preservação do rascunho. Confira [as telas e o roteiro](layout-2027/README.md).

- Passaram 649 testes Rust da suíte padrão, três integrações locais adicionais e dez testes de notificações. Os 94 cenários de interface e integração passaram após atualizar a automação para os novos controles.
- O executável instalado no perfil do usuário foi validado em X11 virtual nos dois temas, com dados fictícios e sem contas de IA. Em 1366 × 768, as capturas do Quadro coincidiram com as da prévia.
- Para repetir o teste de Equipes com as dependências gráficas instaladas, execute os comandos abaixo na raiz do projeto.

```sh
cargo build --locked
python3 scripts/validate_team_decisions.py --binary "$PWD/target/debug/clodagy" --out target/equipes
python3 scripts/validate_team_decisions.py --binary "$PWD/target/debug/clodagy" --out target/equipes --light
```

## Pacotes testados antes da revisão de Equipes

O pacote Debian e o arquivo portátil desta etapa continham o mesmo executável, compilado para glibc 2.35. O arquivo SHA256SUMS identifica os dois pacotes. Esses resultados não validam um pacote Debian com a interface posterior.

- Cargo.toml e Cargo.lock declaram 0.65.0. As versões das dependências foram mantidas. O empacotamento conferiu os hashes dos manifestos nos avisos de terceiros e o arquivo local do ai-memory 3.7.8.
- A formatação passou em `cargo fmt --all -- --check`. A suíte Rust offline passou em 640 testes, incluindo 634 testes do aplicativo e seis testes de integração.
- A rodada adicional passou em três testes com ai-memory local, tmux isolado e um repositório Git descartável com cartões fictícios. O teste auxiliar de terminal roda dentro do tmux.
- Os dez testes JavaScript de roteamento de notificações passaram. A verificação de SSH usou um servidor temporário em 127.0.0.1 com chave de host conferida e uma CLI simulada.
- Em uma raiz temporária do dpkg, foram verificadas instalação limpa, atualização da 0.64.3, reinstalação, remoção e preservação de um perfil fictício. A verificação comparou os executáveis dos dois pacotes.
- Os 71 cenários gráficos passaram, incluindo Equipes, permissões, revisão, tarefas, diagnóstico, falhas, recuperação, terminal e painel móvel em Chromium. Na primeira execução o navegador não confirmou o aviso local. Duas repetições passaram. Dois casos de arraste passaram depois de corrigir o teste para começar no título do cartão, fora do link da issue.

## Privacidade e recuperação

Em **Preferências → Privacidade**, a opção **Ocultar nomes nos avisos do Linux** omite os nomes de tarefas, equipes, cartões e projetos nos próximos avisos. O tipo e a ação de abrir continuam disponíveis. O teste gráfico confirmou que a opção vem ligada em perfil novo e que a alteração persiste após reabrir. Perfis antigos sem essa preferência mantêm o comportamento anterior. Avisos já emitidos não mudam.

Novas pastas de perfil são criadas com acesso restrito ao usuário. Os testes de recuperação verificaram que novas cópias de arquivos antigos com permissões amplas ficam privadas sem mudar o arquivo de origem. As permissões de pastas existentes e de arquivos antigos que não forem substituídos permanecem como estavam. O estado e os arquivos de recuperação contêm dados legíveis pela conta local. As cópias numeradas ficam no disco até a remoção manual.

Os testes cobriram a omissão de dados pessoais no relatório de diagnóstico, a seleção de campos na exportação de equipes, a validação de origem e chave de acesso ao painel e a revalidação das permissões de compartilhamento. Evite salvar o acesso ao painel em um perfil de navegador compartilhado.

## Limites da avaliação

A rodada usou perfis temporários, provedores simulados e serviços locais. Não validou contas reais de IA, Telegram externo, celular físico ou uma nova sessão pela rede Tailscale. A revisão interna não substitui uma auditoria independente. O ensaio anterior de 4 h 24 min com Wayland e GPU nativos foi feito na versão 0.64.3.
