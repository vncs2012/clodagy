# Clodagy 0.59.1 · Conversas dos subagentes

Em **Equipes → Conversa**, selecione um nome em **Agentes**. A tarefa delegada e a resposta aparecem em mensagens separadas. A conversa ocupa a altura disponível e usa a mesma formatação da conversa principal. Nas tabelas de QA, a coluna de evidências quebra o texto em linhas. Tabelas muito largas permitem rolagem horizontal.

[Antes, na 0.59.0](chat/subagentes-0.59.1/antes.png) · [Tema escuro](chat/subagentes-0.59.1/qa-escuro.png) · [Tema claro com painel aberto](chat/subagentes-0.59.1/qa-claro.png) · [Resposta em andamento](chat/subagentes-0.59.1/ao-vivo.png)

## O que foi conferido

Em 15 de dezembro de 2026, os testes de interface no Linux usaram perfis descartáveis, dados fictícios e CLIs simuladas. As capturas mostram esses dados de teste.

- Nas duas execuções salvas do mesmo papel, o relatório abre no início. O seletor troca a execução e **Voltar ao grupo** retorna à conversa principal sem enviar outro pedido.
- **Copiar** preserva o texto completo disponível, inclusive quando a resposta está recolhida. Os testes também cobriram expansão e rolagem.
- Na transmissão simulada, a conversa exibe a resposta em andamento e o resultado final. Os testes unitários cobrem mais de 12 mensagens, um relatório com mais de 16 mil caracteres e a prevenção de respostas duplicadas.
- Passaram 548 testes Rust, as verificações de formatação e Clippy, três cenários de subagentes e nove cenários de regressão de Equipes. O executável abriu e respondeu aos atalhos com glibc 2.35 e X11 do Ubuntu 22.04.

O ajuste é de apresentação. O histórico existente continua no mesmo formato. Ao reabrir uma execução, a conversa mostra os dados que a CLI forneceu e que ficaram salvos.

## Reproduzir os cenários de subagentes

Com o executável compilado e as dependências dos testes de interface instaladas, execute na raiz do projeto.

```sh
scripts/validate_team_subagents.py --binary target/release/clodagy --out /tmp/clodagy-qa-escuro
scripts/validate_team_subagents.py --binary target/release/clodagy --light --out /tmp/clodagy-qa-claro
scripts/validate_team_subagents.py --binary target/release/clodagy --live --out /tmp/clodagy-qa-ao-vivo
```
