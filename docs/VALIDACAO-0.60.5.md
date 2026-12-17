# Clodagy 0.60.5 — Copiar e colar no formulário de Equipes

Em **Equipes → Biblioteca**, abra o [formulário do fluxo](chat/colagem-0.60.5/formulario.png). Use **Colar** ao lado de **Objetivo comum** para inserir um texto ou link, mesmo se ainda não tiver clicado no campo. Com um trecho selecionado, a colagem substitui só esse trecho. Para desfazer, pressione `Ctrl+Z`.

![Objetivo comum preenchido em duas linhas, com Copiar e Colar junto ao título](chat/colagem-0.60.5/objetivo.png)

**Copiar** copia a seleção ou, se nada estiver selecionado, o campo inteiro. Também é possível usar `Ctrl+C`, `Ctrl+V` ou o [menu do botão direito](chat/colagem-0.60.5/menu-objetivo.png). Os campos aceitam texto e links. A colagem respeita o limite de caracteres de cada campo.

Os botões também estão disponíveis em [Nome da equipe, Função, Instrução e Objetivo reutilizável](chat/colagem-0.60.5/campos.png), nos parâmetros do fluxo, nas regras e critérios e no objetivo de uma nova execução. Preencher o formulário mantém a equipe salva intacta até você clicar em **Salvar equipe**. Use **Revisar execução** para [conferir o objetivo antes de iniciar](chat/colagem-0.60.5/revisar.png).

## Validação em 15 de dezembro de 2026

O teste gráfico usou uma equipe de exemplo, uma área de transferência isolada com Xvfb e uma CLI simulada. O teste copiou uma seleção com o teclado e pelo botão, substituiu a segunda linha, moveu o cursor e desfez a troca. Também exercitou o menu do botão direito, a colagem de um link disponível apenas em HTML e a revisão sem iniciar uma execução. A equipe salva e a execução anterior permaneceram iguais.

Em verificações adicionais, os campos de nome, função e instrução mantiveram os textos separados. A colagem também funcionou em um objetivo livre e nos parâmetros `{{tarefa}}` e `{{objetivo}}` de uma skill.

Passaram os 569 testes Rust e os [68 cenários gráficos de integração](chat/colagem-0.60.5/cenarios.json). O Clippy passou em desenvolvimento e produção. A formatação e o Ruff também passaram. O executável usa glibc 2.35 e tem SHA-256 `98376b911501e9927552c65ee9e265d75e8bd719e1885261f4aae66f71a3e456`.

Para reproduzir o teste do formulário, siga os [pré-requisitos da suíte de Equipes](../README.md#validar-a-integração-de-equipes) e rode o comando na raiz do projeto.

```sh
python3 -B scripts/validate_team_workspace.py --form --out /tmp/clodagy-formulario
```
