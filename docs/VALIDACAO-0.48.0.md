# Clodagy 0.48.0 · Mobile 2.0

Em 13 de dezembro de 2026, o painel web embarcado foi exercitado com o aplicativo Linux em uma tela virtual Xvfb. O teste criou um perfil temporário, uma pasta de projeto, um endereço privado de teste e uma CLI Codex simulada. O navegador se conectou ao servidor do aplicativo em loopback. O processo de teste substituiu o Tailscale por um programa inerte.

## Para conferir a interface

| Tarefas | Conversa de equipe | Fluxo |
|---|---|---|
| ![Busca e grupos de tarefas](chat/mobile/tarefas.png) | ![Respostas dos quatro agentes](chat/mobile/equipe.png) | ![Fluxo com dois ramos](chat/mobile/fluxo.png) |

| Nova sala | Plano proposto | Pendências |
|---|---|---|
| ![Equipe e projeto na criação de sala](chat/mobile/nova-sala.png) | ![Plano aguardando revisão no desktop](chat/mobile/plano.png) | ![Decisão, falha e resposta para revisar](chat/mobile/pendencias.png) |

[Fluxo no tema claro](chat/mobile/fluxo-claro.png) · [Monitor do computador e modo econômico](chat/mobile/painel.png) · [Como acessar pelo celular](../README.md#acompanhar-pelo-celular)

Os valores de CPU, RAM e swap da captura refletem o computador inteiro no instante do teste. Não medem o consumo individual do Clodagy.

## O que foi verificado

| Área | Resultado |
|---|---|
| Servidor | Um cliente com o formato antigo de consulta continua funcionando. O servidor rejeitou chave incorreta e origem diferente. O navegador recusou o pareamento com outro host, retirou o fragmento do endereço e voltou à tela de conexão ao receber uma recusa de acesso. |
| Tarefas e equipes | Busca sem acentos, rascunho ao minimizar e restaurar, salas com e sem projeto, leitura de uma conversa por agente e retorno à sala. A lista de equipes omite mensagens, etapas detalhadas e histórico. A consulta de uma sala omite o rascunho do computador. |
| Controle de execução | A simulação recebeu dois pedidos para o coordenador. O primeiro teve resposta direta. O segundo criou um plano pendente no desktop. O log confirmou apenas os dois turnos do coordenador, sem execução dos membros. |
| Navegação | Chromium com toque simulado, teclado, temas claro e escuro, larguras de 320, 375, 390, 768, 830 e 1440 pixels. Foram conferidos a largura da página, o nome dos controles, a posição da navegação, a seleção por toque, o gesto de pinça, os botões de zoom e as quatro dependências do exemplo. |
| Instalação e alertas | O Chromium não indicou erros de instalação. O teste conferiu o manifesto, os tamanhos dos ícones, o registro do service worker e a ausência de entradas em Cache Storage. Um plano recebido do desktop gerou uma notificação. Para testar falha, aprovação e conclusão rápidas, o roteiro simulou essas três transições nas respostas recebidas pelo navegador. |
| Monitor e economia | O roteiro conferiu a amostragem de CPU, os totais de memória, a pausa entre atualizações automáticas e a atualização manual no modo econômico. A consulta comum não solicita a leitura de recursos do computador. |
| Regressão | A suíte Rust passou nos 416 testes, incluindo os de tmux e ai-memory, com dados temporários. A formatação e o Clippy passaram com avisos tratados como erro. Na janela nativa, o ensaio com quatro papéis completou implementação, revisão liberada manualmente, testes em paralelo e entrega. O ensaio com projeto também verificou a síntese, as menções, o descarte de plano e a recuperação após reiniciar. |

## Como reproduzir

Use o toolchain Rust do projeto, um executável local do ai-memory, tmux, Xvfb, xdotool, Python 3 com Pillow, Node.js e o módulo Playwright com o Chromium instalado. As ferramentas de teste ficam fora do aplicativo distribuído.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
CLODAGY_TEST_TMUX="$(command -v tmux)" cargo test --locked -- --include-ignored --test-threads=3
cargo build --locked --release
python3 -B scripts/validate_mobile.py --binary target/release/clodagy --out /tmp/clodagy-mobile
python3 -B scripts/validate_team_chat.py --binary target/release/clodagy --parallel
python3 -B scripts/validate_team_chat.py --binary target/release/clodagy --project
```

## Limites

O teste em Chromium não cobre a instalação em um Android ou iPhone real, a conexão externa via Tailscale ou a suspensão imposta pelo sistema operacional do celular. O navegador precisa continuar consultando o Clodagy para emitir novos avisos. Não há serviço externo de push. A validação não usou credenciais de provedores, não mediu a bateria do aparelho e não repetiu o [ensaio de duas horas da versão anterior](VALIDACAO-0.47.1.md).
