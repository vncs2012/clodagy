# Clodagy 0.51.0 · Autonomia supervisionada

Em 15 de dezembro de 2026, o teste principal autorizou três cartões de uma sala com seis. O Clodagy abriu uma conversa por cartão, na ordem **Triagem → Pesquisa → Triagem**. A Pesquisa recebeu o cartão sem responsável. O cartão bloqueado, o que exigia liberação e o que ficou fora da seleção permaneceram intactos.

| Antes de iniciar | Durante o segundo cartão |
|---|---|
| ![Seleção de três dos quatro cartões aptos](chat/autonomia/revisao.png) | ![Progresso, consumo, próximos cartões e opção de parada](chat/autonomia/andamento.png) |

## Resultados dos testes gráficos

Os **11 cenários novos** usaram o aplicativo Linux em Xvfb, com projetos temporários e uma CLI que simulou o protocolo do Codex.

| Cenário | Comportamento observado |
|---|---|
| [Execução normal](chat/autonomia/resultado.png) | Cancelar a prévia preservou o rascunho e não iniciou uma CLI. Após a confirmação, os três cartões terminaram com sessões distintas e 300 tokens simulados. A sala manteve as rodadas após reiniciar. |
| [Escolha do responsável](chat/autonomia/selecao.png) | Com limite de duas rodadas, o teste desmarcou o primeiro cartão e mudou a sugestão do segundo para Triagem. Só esse cartão começou e a tarefa usou o papel escolhido. |
| [Parada solicitada](chat/autonomia/parada.png) | O primeiro cartão terminou. Os próximos conservaram estado e responsável, inclusive o cartão sem dono. |
| Falha | A falha simulada bloqueou o primeiro cartão e impediu os demais envios. |
| Reinício | Encerrar o aplicativo durante o turno interrompeu o trabalho. Reabrir preservou o cartão bloqueado e não reenviou o pedido. |
| Teto global de 100 tokens | O primeiro turno usou 100 tokens. O segundo ficou de fora. |
| [Teto global de 200 tokens](chat/autonomia/limite.png) | A CLI informou tokens sem preço conhecido. Dois turnos de 100 tokens foram aceitos. O terceiro ficou de fora. |
| Teto local de 500 tokens | Sem medição do primeiro cartão, a execução parou antes do segundo. |
| Sem teto de tokens | Mesmo sem contagem da CLI, o lote concluiu os três cartões autorizados e indicou medição parcial. |
| [Duas salas e uma vaga](chat/autonomia/aguardando.png) | O segundo lote aguardou enquanto o primeiro ocupava a única vaga. Cancelar o segundo deixou o quadro intacto. A liberação da vaga não iniciou outra conversa. |
| [Janela mínima](chat/autonomia/janela.png) | Em 500 × 430, os cartões rolaram com o rodapé visível. Esc fechou a prévia sem alterar cartões ou disparar a CLI. |

A regressão incluiu os [três cenários de quadro e continuidade](VALIDACAO-0.50.0.md#como-reproduzir) e os [19 cenários de chat, apoio, paralelismo, pareceres e receitas](VALIDACAO-0.49.0.md#reprodução). Ao todo foram **33 cenários de desktop**. As verificações do painel móvel e de sua API usaram Chromium e Playwright em loopback, com um substituto local do Tailscale.

## Verificação técnica

- A base 0.50.0 passou nos 465 testes Rust. A versão 0.51.0 passou nos **478 testes**, incluindo os normalmente ignorados. Os 13 testes adicionais cobrem sugestões, autorizações, seleção, limites, sessões e falhas.
- O teste de repositórios Git distintos passou a fixar as datas dos commits de teste. Assim, a verificação de origem continua válida mesmo que a criação das duas bases atravesse a virada de um segundo. Os testes do quadro passaram a aguardar a renderização das abas e da seção de apoio.
- A verificação inclui formatação, Clippy em desenvolvimento e produção, Ruff nos scripts de validação e análise de sintaxe JavaScript.
- O executável abriu com X11 e glibc 2.35 do Ubuntu 22.04. O verificador de distribuição compara os binários dos dois pacotes e exercita instalação, reinstalação e remoção em uma raiz descartável com banco dpkg próprio.
- SHA-256 do executável verificado — `057457bca2ce97e469e0644b203d5385c4688fb5d642fe137b17fc97168290b2`. As somas dos pacotes ficam em `dist/SHA256SUMS`.

## Limites

A distribuição de papéis é local e determinística. Ela compara palavras do cartão e do papel, usando a carga de cartões abertos e a ordem da equipe como desempates. A confirmação vale para a seleção exibida e expira quando o aplicativo fecha. O teto de tokens depende da medição da CLI e é conferido entre envios. Um turno em andamento pode ultrapassá-lo. Conversas novas usam a mesma pasta e podem observar arquivos modificados nas etapas anteriores.

A qualidade de respostas de modelos reais, a cobrança dos provedores e o acesso em telefone físico ou rede externa ficaram fora do ensaio.

## Como reproduzir

Siga o [guia de compilação](../README.md#desenvolvimento-e-distribuição). Os testes usam sockets locais, tmux, Xvfb, xdotool e Pillow. A validação móvel também usa Node.js, Chromium e Playwright.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --release --all-targets -- -D warnings
cargo test --locked -- --include-ignored --test-threads=3
ruff check scripts/validate_team_autonomy.py scripts/validate_team_board.py scripts/validate_team_chat.py scripts/validate_mobile.py
node --check assets/remote/mobile.js
node --check scripts/validate_mobile.cjs

for caso in standard selection stop failure restart budget unmetered waiting narrow
do
    python3 -B scripts/validate_team_autonomy.py --scenario "$caso" --out "/tmp/clodagy-autonomia-$caso"
done
python3 -B scripts/validate_mobile.py --out /tmp/clodagy-mobile
python3 -B scripts/validate_mobile.py --delegation
python3 -B scripts/validate_distribution.py dist/clodagy_0.51.0_amd64.deb dist/clodagy-0.51.0-linux-x86_64.tar.gz
```

O cenário `budget` executa os três testes com teto. As rotinas de regressão estão descritas nos relatórios das duas versões anteriores.
