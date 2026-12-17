# Clodagy 0.60.0 · Consolidação de Equipes

Validação de 15 de dezembro de 2026 no Linux x86-64. Esta versão reúne salas e fluxos em uma visão geral, dá acesso às mensagens anteriores no computador e melhora a leitura de respostas no painel móvel. Não há migração dos dados das conversas.

## Encontrar uma pendência e continuar na sala certa

Em **Equipes → Visão geral**, a lista mostra as salas salvas e o fluxo atual de cada projeto. Em uma janela estreita, abra **Grupos e agentes** para ver o atalho. A busca aceita nome, projeto e identificador, como `#5`. Os filtros contam itens que correspondem à busca e ao projeto selecionado. Uma sala pode aparecer em mais de um filtro.

A lista prioriza decisões e problemas da rodada, depois atividades em andamento e mensagens novas. **Revisar plano** abre a confirmação do plano. **Revisar etapa** leva à etapa correspondente no fluxo. Uma solicitação da CLI abre a tarefa que recebeu o pedido. Cada decisão permanece na tela de origem.

![Visão geral com duas salas de mesmo nome em projetos diferentes](chat/consolidacao-0.60/geral-escuro.png)

[Tema claro](chat/consolidacao-0.60/geral-claro.png) · [Janela compacta](chat/consolidacao-0.60/compacto-escuro.png) · [Plano pendente](chat/consolidacao-0.60/plano-escuro.png) · [Etapa interrompida](chat/consolidacao-0.60/etapa-escuro.png)

No ensaio, duas salas chamadas **Revisão do cadastro** pertenciam a projetos diferentes. A busca pelo identificador abriu o quadro do projeto Portal. A revisão de um plano preparado a partir do cartão e seu descarte não dispararam turnos. A mensagem no outro projeto continuou não lida até a abertura da caixa **Mensagens**. O rascunho, o fluxo original e o cartão foram preservados.

## Ler respostas anteriores

As conversas de sala, projeto, orquestrador e papéis da equipe mostram as respostas expandidas. **Anteriores** e **Mais recentes** percorrem páginas de até 32 mensagens. Na conversa com 38 mensagens, foi possível [voltar às seis primeiras](chat/consolidacao-0.60/anteriores-escuro.png) e retornar às recentes. Em um teste com 80 mensagens, a chegada de uma nova resposta e a troca de conversa preservaram o ponto de leitura da página antiga. O histórico continua sujeito aos limites do que foi registrado e salvo.

No celular, respostas de agentes usam títulos, listas, citações, blocos de código e tabelas. A rolagem lateral fica dentro da tabela. **Copiar** preserva a marcação e todo o texto entregue ao painel. HTML e endereços presentes nas mensagens permanecem como texto. Os limites de transmissão e as permissões de visitantes continuam os mesmos.

[Transmissão em 320 px](chat/consolidacao-0.60/subagente-320-ao-vivo.png) · [Resultado em 390 px](chat/consolidacao-0.60/subagente-390-claro.png)

## Verificações

| Área | Resultado |
|---|---|
| Código | Passaram 557 testes Rust, incluindo os normalmente ignorados. Formatação, Clippy em desenvolvimento e produção com avisos tratados como erros, Ruff e sintaxe dos scripts JavaScript passaram. |
| Interface | Os [61 cenários de integração](chat/consolidacao-0.60/cenarios.json) registraram código zero para o mesmo executável. Cobriram conversas, continuidade, modelos, esforço, quadro, aprovação, revisão, delegação, autonomia, mensagens, convidados, SSH simulado e painel móvel. |
| Dados e recuperação | Após encerramento forçado não houve reenvio. O backup válido sobreviveu a um dano simulado e o terminal persistente manteve PID e entrada ao ser reaberto. |
| CLIs instaladas | Codex CLI 0.177.1 e Claude Code 2.1.339 executaram turnos simultâneos, com conclusão em ordem inversa e mensagens isoladas por projeto. Foram usados perfis temporários e respostas HTTP locais. |
| Painel móvel | Chromium com servidor local e testes específicos de formatação e cópia com dados sintéticos. A resposta final substituiu a prévia sem repetir a tabela. |
| Telegram | Uma compilação separada com transporte simulado passou por vínculo, recebimento, revisão, falha, reconexão e desvínculo. |
| Linux | A janela abriu, navegou e fechou com X11 e glibc 2.35 do Ubuntu 22.04. |

Os ensaios não usaram contas reais, Telegram externo, um segundo computador via SSH ou um celular físico. O identificador SHA-256 do executável testado é `642f7f8a414b06417e0d354e073ffed13a349ee5d3e7b2f727dccb0a3c3a30e1`.

## Reprodução no código-fonte

Consulte os [pré-requisitos e comandos da suíte de integração](../README.md#validar-a-integração-de-equipes). Para repetir somente os casos novos, use os comandos abaixo na raiz do projeto com a compilação de produção disponível.

```sh
cargo test --locked -- --include-ignored --test-threads=3
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --release --all-targets -- -D warnings
python3 -B scripts/validate_team_overview.py --out /tmp/clodagy-visao
python3 -B scripts/validate_team_overview.py --light --out /tmp/clodagy-visao-clara
CLODAGY_TEST_OUT=/tmp/clodagy-mensagens node scripts/validate_mobile_messages.cjs
```
