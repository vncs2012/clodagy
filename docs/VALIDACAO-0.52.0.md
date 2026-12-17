# Clodagy 0.52.0 · Decisões de equipe pelo celular

Em 15 de dezembro de 2026, o painel móvel recebeu três pedidos de revisão em salas diferentes. Na primeira, a aprovação com evidência liberou a entrega após a verificação do candidato Git. Na segunda, a recusa impediu o envio da etapa. Na terceira, o parecer desfavorável bloqueou a entrega. O teste conferiu o histórico gravado e os turnos efetivamente enviados à CLI simulada.

| Plano de três etapas | Parecer com evidência | Lote de cartões |
|---|---|---|
| ![Prévia do objetivo, dos critérios e da primeira etapa](chat/supervisao/plano.png) | ![Revisão da resposta e justificativa digitada no celular](chat/supervisao/parecer.png) | ![Cartão atual, consumo, fila e botão para parar](chat/supervisao/lote.png) |

## Como ativar

Com o acesso remoto ativo, marque [Permitir decisões de equipe pelo celular](chat/supervisao/preferencias.png) em **Preferências → Acesso remoto** no computador. Quem tem o link poderá decidir enquanto a opção estiver marcada. A permissão começa desligada e termina ao fechar o aplicativo ou desativar o acesso, inclusive com o link salvo. No celular, abra [Pendências](chat/supervisao/pendencias.png) e selecione a equipe.

A decisão vale para a sala ou execução, a rodada e a etapa exibidas. O computador confere a versão recebida antes de aplicar a escolha. Uma decisão pelo celular não concede confiança a uma pasta nem altera os limites de execução.

## Testes no aplicativo e no Chromium

O ensaio usou o executável Linux de produção, Xvfb, Chromium com eventos de toque, Playwright e o servidor local do Clodagy. O navegador fez as confirmações pela interface. As verificações adicionais da API usaram o mesmo servidor. Cada cenário usou um perfil temporário.

| Caso | Resultado observado |
|---|---|
| Permissão inicial | O perfil com link salvo iniciou com a opção desligada. O painel orientou a decidir no computador e o servidor recusou a tentativa de iniciar um plano. |
| Confirmação do plano | Voltar preservou o plano sem envio. Iniciar executou a primeira etapa. Descartar o plano de outra sala não iniciou um agente. Recriar o mesmo pedido produziu uma versão diferente. |
| [Liberação](chat/supervisao/liberacao.png) | A liberação encaminhou a revisão para a fila. A recusa cancelou apenas a etapa escolhida e deixou a entrega bloqueada. |
| Parecer | Uma evidência em branco recebeu HTTP 400. A aprovação com texto foi gravada como decisão manual. O fluxo completou as três etapas. A [reprovação em 320 × 640](chat/supervisao/reprovacao.png) registrou a justificativa e impediu o envio da entrega. |
| [Revogação](chat/supervisao/revogacao.png) | Desmarcar a opção no computador fechou as ações do parecer em revisão. Reativar exigiu outra confirmação. Versões repetidas, antigas, de outra sala ou usadas com uma ação incompatível receberam HTTP 409. |
| [Parada durante a execução](chat/supervisao/encerrado.png) | O lote iniciado no computador apareceu no celular mesmo antes da autorização. Após o pedido de parada, terminou com um cartão de três e 100 tokens simulados. Os dois seguintes permaneceram intactos. |
| [Cancelamento durante a espera](chat/supervisao/cancelamento.png) | Outra sala ocupava a vaga. Cancelar o lote em espera preservou o cartão, sem criar tarefa ou consumir tokens. O agente continuou sem receber o pedido quando a vaga ficou livre. |

## Cobertura e limites

- A base local 0.51.0 passou em 479 testes Rust. A 0.52.0 passou em **485**, incluindo os normalmente ignorados. Os seis novos testes cobrem a permissão da sessão, evidências, prévia, limites de texto, liberação e recusa.
- Os **33 cenários de desktop** passaram com o executável de produção. Foram 11 de [autonomia](VALIDACAO-0.51.0.md#como-reproduzir), três de [quadro e continuidade](VALIDACAO-0.50.0.md#como-reproduzir) e 19 de [chat, apoio, paralelismo, pareceres e receitas](VALIDACAO-0.49.0.md#reprodução).
- O painel anterior passou nos testes de pareamento, tarefas, salas, quadro, fluxo, pendências, alertas, monitoramento e economia. A API identificou os apoios e preservou os bloqueios de envio durante a delegação.
- A formatação Rust, o Clippy nos perfis de desenvolvimento e produção, o Ruff e a sintaxe JavaScript passaram. O aplicativo abriu com X11 e glibc 2.35 do Ubuntu 22.04.
- O teste de distribuição compara os executáveis do pacote Debian e do portátil. Instala, reinstala e remove o programa em uma raiz temporária com banco dpkg próprio, preservando a configuração de teste.
- SHA-256 do executável testado — `6a553f2f8b7c739c47429a3f78348ff33c22fd2080425482b0c47730d6990a9e`. As somas dos pacotes ficam em `dist/SHA256SUMS`.

A prévia de um plano simples admite até 8 KiB por instrução e 4.000 bytes por objetivo, restrições ou critérios. Quando o plano excede os limites, usa opções avançadas ou precisa de autorização de pasta, a decisão fica no computador. Etapas com receitas de validação e decisões com rascunho local também exigem o computador. No parecer, o painel usa um trecho da resposta original e oferece acesso à conversa. A evidência aceita de 1 a 4.000 caracteres.

Os testes usaram CLIs simuladas e conexão local em loopback. Não avaliaram um telefone físico, o acesso externo pelo Tailscale, a qualidade das respostas de modelos reais ou a cobrança de provedores.

## Como reproduzir

Siga as [instruções de compilação](../README.md#desenvolvimento-e-distribuição). Os ensaios usam sockets locais, tmux, Xvfb, xdotool, Pillow, Node.js e Playwright com Chromium. Para os 33 cenários do desktop, consulte os comandos nos três relatórios de regressão ligados acima.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --release --all-targets -- -D warnings
cargo test --locked -- --include-ignored --test-threads=3
ruff check scripts/validate_team_mobile.py scripts/validate_mobile.py scripts/validate_team_autonomy.py scripts/validate_team_board.py scripts/validate_team_chat.py
for script in assets/remote/*.js scripts/validate*mobile.cjs
do
    node --check "$script" || exit 1
done
python3 -B scripts/validate_team_mobile.py --out /tmp/clodagy-equipes-mobile
python3 -B scripts/validate_mobile.py --out /tmp/clodagy-mobile
python3 -B scripts/validate_mobile.py --delegation
python3 -B scripts/validate_distribution.py dist/clodagy_0.52.0_amd64.deb dist/clodagy-0.52.0-linux-x86_64.tar.gz
```
