# Clodagy 0.38.0 · Aceite de equipes

Em **Equipes**, abra a revisão de uma rodada e escolha **Regras, evidências e conhecimento**. O [guia de uso](../README.md#pareceres-e-evidências) descreve os dois controles de decisão e a consulta às fontes locais.

## Resultados da fase 1

O teste usou três papéis com dependências em série. A implementação modificou um cadastro em um repositório Git descartável. A CLI de QA terminou com sucesso nos cenários abaixo. A tarefa da entrega só foi criada quando os requisitos de aceite foram atendidos.

| Cenário | Resultado observado |
|---|---|
| Parecer favorável e versão estável | A entrega começou sobre o mesmo código. |
| [Parecer desfavorável](chat/equipes-aceite/reprovacao.png) | A evidência indicou o campo ausente. A entrega ficou bloqueada mesmo com o turno concluído. |
| Sem parecer estruturado | A decisão ficou pendente. Ao reiniciar o aplicativo, a rodada foi interrompida e nenhum agente foi reenviado. |
| [Decisão manual](chat/equipes-aceite/decisao.png) | O formulário exigiu uma evidência. A aprovação registrou a autoria manual e a entrega usou a mesma versão. |
| [Código alterado durante o QA](chat/equipes-aceite/versao.png) | O parecer favorável permaneceu no recibo com o motivo do bloqueio. |
| [Validação local com sucesso](chat/equipes-aceite/validacao.png) | O terminal executou o comando selecionado, registrou a versão e devolveu código zero. |
| Validação local com erro | A saída 7 bloqueou a entrega. |
| Comando bem-sucedido que alterou o código | A nova versão impediu a entrega mesmo com saída zero. |

![Fluxo com reprovação no QA e entrega bloqueada](chat/equipes-aceite/reprovacao.png)

## Conhecimento local

O cenário gráfico usou duas rotinas fictícias. Na [prévia da etapa](chat/equipes-aceite/referencia.png), a seleção de uma rotina não disparou mensagens. O trecho confirmado apareceu apenas no pedido de QA. O texto da outra rotina e o caminho da fonte ficaram fora de todos os pedidos. Os arquivos de origem mantiveram o mesmo conteúdo. O [aprendizado salvo](chat/equipes-aceite/aprendizado.png) ficou associado à tarefa de QA no projeto.

A consulta ao catálogo real foi separada do teste de envio. Nenhum documento real do GALES foi anexado a uma rodada de teste. Os testes de importação usaram uma cópia local da seu-bugnaldo, dados fictícios no tema claro e uma sugestão do Claude Code instalado com provedor simulado em loopback. O cenário sem Git manteve o parecer favorável do agente aguardando confirmação humana.

## Verificações

- Passaram 274 testes em Rust, incluindo integração local com ai-memory, tmux e fila de validações. A formatação e o Clippy passaram sem avisos.
- Passaram 27 cenários gráficos em X11 virtual. Foram oito de aceite, um de conhecimento, três de chat de equipe, três de importação e doze de regressão. Entre as regressões estão cancelamento, reinício, delegação, concorrência entre projetos e compatibilidade com as bibliotecas do Ubuntu 22.04.
- O executável de teste Linux x86-64 exige no máximo a versão de símbolo GLIBC_2.35. SHA-256 `45b7944f9c75e51fa0dbc3e7647c2cb68b0327c6069d9c6fd55ef53c819c2563`.

As simulações exercitam a interface, os pedidos efetivamente enviados às CLIs de teste e os resultados gravados. As receitas, as verificações Git e a fila rodam localmente. Não foram usados provedores remotos, contas de produção ou tarefas do GitLab. A identificação da versão observa alterações em pontos definidos da rodada e não bloqueia edições concorrentes. O conteúdo semântico de uma evidência declarada pelo agente ainda requer avaliação.

## Reprodução dos novos cenários

Com Rust, Git, Python 3, Xvfb, xdotool e Pillow disponíveis, execute a partir da raiz do projeto.

```sh
cargo fmt --all --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked -- --include-ignored
cargo build --release --locked
for caso in pass fail pending manual changed
do
    python3 scripts/validate_team_chat.py --verdict "$caso"
done
for caso in ok fail changed
do
    python3 scripts/validate_team_chat.py --recipe "$caso"
done
python3 scripts/validate_team_knowledge.py --binary target/release/clodagy
```

Os scripts gráficos criam perfis e telas descartáveis. Use `--out` com uma pasta para salvar as capturas. Os testes marcados como ignorados precisam das ferramentas locais indicadas no [guia de instalação e testes](../README.md#instalação-no-linux-x86-64).
