# Clodagy 0.37.0 · Chat de equipe

Em **Equipes** (Ctrl+Alt+E), escolha **Chat de equipe** para conversar ou **Executar fluxo** para usar a sequência salva. Veja o [guia de uso](../README.md#chat-de-equipe).

## O que foi testado

Os testes de interface abriram o aplicativo Linux em uma tela X11 virtual de 1140 × 900, com perfis temporários. As capturas mostram o aplicativo em execução. O Codex simulado forneceu mensagens e eventos determinísticos.

| Cenário | Verificação |
|---|---|
| [Criação sem projeto](chat/equipes-conversa/criar.png) | A conversa foi criada sem enviar mensagens. O orquestrador e os dois papéis trabalharam na mesma pasta temporária. |
| [Plano com projeto](chat/equipes-conversa/plano-claro.png) | No tema claro, o projeto manteve a conversa anterior. A distribuição proposta aguardou confirmação. |
| [Atividade do agente](chat/equipes-conversa/atividade.png) | A tarefa selecionada mostrou a instrução da rodada, o tempo e o evento de arquivo informado pela CLI antes de terminar. |
| [Retornos no chat](chat/equipes-conversa/resultado.png) | Só a revisão recebeu o contexto da liberação. A resposta do implementador foi omitida do pedido da revisão. A síntese autorizada recebeu trechos dos dois resultados. |
| [Equipe inteira](chat/equipes-conversa/todos.png) | `@todos` preparou quatro etapas sem invocar o orquestrador. Os testes terminaram enquanto a revisão aguardava liberação. A entrega só começou depois das duas etapas. |

![Grafo da rodada com uma etapa aguardando liberação](chat/equipes-conversa/fluxo.png)

A validação também enviou uma pergunta com resposta direta, um pedido que provocou JSON inválido, uma correção para `@1` e um plano descartado. Ao reabrir a aplicação com `@2` aguardando liberação, a rodada ficou interrompida sem reenvio. A conversa conservou o resultado anterior. Os testes de persistência verificaram a separação entre dois chats e um fluxo tradicional, inclusive ao vincular uma família de conversas a um projeto.

## Limites da validação

As CLIs locais continuam responsáveis pela autenticação, ferramentas e permissões. O pedido de planejamento orienta o orquestrador a não usar ferramentas, sem restringir tecnicamente as permissões da CLI. A confirmação da rodada controla o início dos agentes pelo Clodagy. Cada nova rodada ou correção depende da sua confirmação.

Não foram usadas contas reais para executar as rodadas. Os testes não medem a qualidade do planejamento por um modelo externo ou o consumo de cota. Eventos de ferramentas dependem do que a CLI informa enquanto o aplicativo está aberto. A independência da revisão se refere ao texto encaminhado. As etapas compartilham o sistema de arquivos.

## Verificações da versão

- Passaram 253 testes Rust, a conferência de formatação e o Clippy com avisos tratados como erro.
- Passaram os três cenários de chat acima e 12 cenários gráficos de regressão. A suíte inclui os fluxos tradicionais, cancelamento, recuperação, concorrência, modelos, delegação e inicialização com a glibc 2.35 do Ubuntu 22.04.
- Os testes de importação usaram uma cópia da `seu-bugnaldo`, dados sintéticos no tema claro e o Claude Code instalado com um provedor local simulado. Nenhuma tarefa do GitLab foi iniciada.
- O executável Linux x86-64 utilizado nos testes de interface tem SHA-256 `45ac660ff296cac31f1c67668391d3acefa8370336ac5af360209c60bcf3a812`. Consulte as [instruções de instalação](../README.md#instalação-no-linux-x86-64).

## Reprodução

Os cenários de chat precisam de Xvfb, xdotool e Pillow. O script cria e encerra o próprio servidor gráfico. Para guardar as capturas, acrescente `--out /tmp/clodagy-chat`.

```sh
cargo fmt --all --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked -- --include-ignored
cargo build --release --locked
python3 scripts/validate_team_chat.py
python3 scripts/validate_team_chat.py --project --light
python3 scripts/validate_team_chat.py --parallel
```
